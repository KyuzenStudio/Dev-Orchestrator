# Technical Specification --- Dev Orchestrator

**Version:** 0.2.0\
**Target:** Windows 10/11 x64\
**Frontend:** GPUI and GPUI Kit\
**Backend:** Rust\
**Configuration:** TOML\
**Initial scope:** Project-based orchestration; manual startup

## 1. Architecture

``` text
Native GPUI window
  │ Typed Rust channels
  ▼
Rust application layer
  ├── Project repository
  ├── TOML parser + validator
  ├── Dependency planner
  ├── Orchestration state machine
  ├── Process supervisor
  └── Log/event broadcaster
          │
          ▼
Windows process APIs
  ├── CreateProcess via Rust process facilities
  ├── stdout/stderr pipes
  └── Windows Job Objects
          │
          ▼
Native host processes
  dotnet / bun / redis-server / ngrok / ...
```

The frontend is presentation and user interaction. Process ownership,
configuration validation, dependency planning, and lifecycle state are
authoritative in Rust.

## 2. Repository layout

``` text
dev-orchestrator/
├── Cargo.toml
├── Cargo.lock
├── apps/desktop/
├── crates/
│   ├── orchestrator-core/
│   ├── orchestrator-app/
│   └── orchestrator-platform/
├── scripts/
├── docs/
├── PRD.md
├── SPEC.md
├── AGENTS.md
└── README.md
```

Keep modules small and separated by responsibility. Do not put process
supervision logic inside GPUI views. See `docs/ARCHITECTURE.md` for crate responsibilities.

## 3. Project configuration

The project configuration filename is `dev-orchestrator.toml`, located
at the project root.

### Example

``` toml
version = 1
name = "WebTopup"

[project]
# Optional metadata can be added in later schema versions.

[[services]]
id = "redis"
name = "Redis"
program = "redis-server"
args = ["./redis.conf"]
cwd = "./tools/redis"
depends_on = []
startup_timeout_ms = 10000
shutdown_timeout_ms = 5000

[[services]]
id = "backend"
name = "Backend"
program = "dotnet"
args = ["watch", "run"]
cwd = "./backend"
depends_on = ["redis"]
startup_timeout_ms = 30000
shutdown_timeout_ms = 10000

[services.env]
ASPNETCORE_ENVIRONMENT = "Development"

[[services]]
id = "frontend"
name = "Frontend"
program = "bun"
args = ["run", "dev"]
cwd = "./frontend"
depends_on = ["backend"]
startup_timeout_ms = 30000
shutdown_timeout_ms = 5000

[[services]]
id = "ngrok"
name = "Ngrok"
program = "ngrok"
args = ["http", "5210"]
cwd = "."
depends_on = ["backend"]
startup_timeout_ms = 15000
shutdown_timeout_ms = 5000
```

**Schema note:** TOML table placement matters. In the implementation,
environment variables should be represented as a per-service nested
table. The example above is illustrative; the canonical serialized
schema should use an unambiguous layout such as:

``` toml
[[services]]
id = "backend"
name = "Backend"
program = "dotnet"
args = ["watch", "run"]
cwd = "./backend"
depends_on = ["redis"]
startup_timeout_ms = 30000
shutdown_timeout_ms = 10000

[services.env]
ASPNETCORE_ENVIRONMENT = "Development"
```

When multiple `[[services]]` entries are present, ensure the
parser/serializer correctly associates each `[services.env]` table with
its corresponding service. Add round-trip tests before treating the
format as stable.

### Data model

``` rust
struct ProjectConfig {
    version: u32,
    name: String,
    services: Vec<ServiceConfig>,
}

struct ServiceConfig {
    id: String,
    name: String,
    description: Option<String>,
    endpoint: Option<Endpoint>,
    readiness: Option<String>,
    profiles: Vec<String>,
    task: bool,
    restart_limit: u8,
    program: String,
    args: Vec<String>,
    cwd: Option<String>,
    env: BTreeMap<String, String>,
    depends_on: Vec<String>,
    startup_timeout_ms: Option<u64>,
    shutdown_timeout_ms: Option<u64>,
}
```

Use concrete Rust structs and validated types. Do not expose internal
process handles to the frontend.

The optional service `endpoint` is a host and port (localhost, IPv4 or
bracketed IPv6; port 1–65535) with optional HTTP, HTTPS or TCP scheme.
It overrides address detection and enables an advisory local port check.
Only an explicit `readiness` setting gates dependents. TCP addresses support copying but not browser navigation.

### Path resolution

-   Project root is the directory containing `dev-orchestrator.toml`.
-   Relative `cwd` resolves against project root.
-   Absolute paths are allowed.
-   Normalize and validate the resolved working directory before spawn.
-   Do not silently fall back to a different directory if the configured
    path does not exist.
-   The executable is resolved by Windows process search rules unless an
    absolute path is supplied. Show spawn failures clearly.

## 4. Configuration validation

Validate before any process is started: - Supported configuration
version. - Non-empty project name. - Unique service IDs. - Non-empty
service names and executable paths. - Valid argument and environment
structures. - Existing working directories. - Every dependency
references an existing service. - No self-dependencies. - No dependency
cycles. - No duplicate dependency IDs. - Positive timeout values within
a safe implementation limit.

Validation errors should include a machine-readable code, message, and
optional service ID/field.

## 5. Dependency planning

Treat services as a directed graph. If service B depends on A, A must
start before B.

-   Validate the graph using topological sorting.
-   Start independent services concurrently in batches of up to four.
-   A dependent service starts only after all dependencies have
    reached the defined `Running` condition and passed any configured
    readiness check (loopback HTTP(S) 2xx, TCP connect or literal log match).
-   Profiles select a named subset plus its dependencies. Manual quick
    tasks cannot join profiles, be dependencies, restart automatically or
    have readiness probes. Start all skips tasks. Zero exit is success.
-   Recovery is opt-in (0–10 attempts), with exponential backoff capped
    at 32 seconds. Stop and shutdown cancel recovery.
-   If a dependency fails, mark dependent services as blocked/failed
    with a reason; do not spawn them.
-   Stop in reverse topological order.
-   Do not rely on TOML declaration order for correctness.
-   Make ordering deterministic among otherwise independent services
    (for example, stable order by configuration position).

**MVP readiness definition:** `Running` means the OS process was spawned
and has not yet exited. It does not guarantee that an HTTP endpoint,
database, or TCP port is ready. Keep this distinction visible in UI and
documentation.

## 6. Process supervision

### Spawn

Use Rust's process APIs with: - `program` as executable. - `args` as a
vector, never a pre-joined command string. - configured `current_dir`. -
inherited environment plus configured overrides. - piped stdout and
stderr. - no hidden shell by default.

Do not invoke `cmd.exe /C`, PowerShell, or another shell implicitly. If
shell syntax is ever supported, it must be an explicit opt-in execution
mode with a warning and separate validation.

### Ownership and Windows cleanup

-   Retain the child process handle for the lifetime of the managed
    process.
-   Use a Windows Job Object configured for process-tree
    ownership/termination where practical.
-   Assign the child to the Job Object as early as possible; handle
    assignment failure explicitly.
-   Do not kill processes by PID alone.
-   On Stop, request graceful termination where supported, wait for the
    configured timeout, then terminate the owned Job Object as a final
    fallback.
-   Avoid `taskkill /IM` or image-name-based termination.
-   Closing with active services defaults to confirmation. Users can
    instead choose tray or stop-and-exit. Exit stops all sessions.

### State machine

``` text
Stopped → Starting → Running → Stopping → Stopped
                 ↘ Failed      ↗
Running → Failed (nonzero exit) or Exited (zero exit)
Failed or Exited → Starting (explicit restart)
```

State updates must be serialized per service. Reject or safely coalesce
conflicting lifecycle operations.

`orchestrator_core::State` carries status, optional PID, start timestamp,
exit code and structured error. Each `Transition` identifies the session
and the index of its service.

## 7. Logs and integrated terminal

-   Read stdout and stderr concurrently to avoid pipe deadlocks.
-   Emit structured log events containing project ID, service ID, stream
    (`stdout`/`stderr`/`system`), timestamp, and text.
-   Preserve line boundaries where possible; handle partial lines and
    non-UTF-8 output safely.
-   Do not block process supervision while the UI is not listening.
-   Keep a bounded in-memory ring buffer per project/session. Define a
    default cap and expose truncation/dropped-output state.
-   Clearing the UI buffer must not restart or signal a process.
-   Do not persist logs by default in MVP.
-   The MVP terminal is a log console, not a full PTY. It displays
    output and supports selection/copy/filtering; it does not provide
    interactive stdin, shell prompts, or terminal emulation. A true
    interactive terminal/PTY is a later feature.

## 8. In-process command and event contract

The desktop submits `Request` values to `orchestrator_app::Client`.
Project requests open, create, remove, edit, validate and save. Control
requests carry a session ID, action and optional target. Shutdown stops
the managed processes before the application exits.

Replies carry `Result<Response>`. Separate channels deliver lifecycle
transitions, optional usage samples and bounded output batches. Route
changes only to matching sessions. Render output only for the selected
session. Keep up to eight independently supervised projects. Clearing visible logs is local to the desktop view.

## 9. Frontend behavior

Suggested screens/components: - Project selection/open screen. - Project
dashboard. - Service cards/list with status and individual controls. -
Start All / Stop All controls. - Integrated log terminal with service
filter and stream filter. - Configuration validation/error view. -
Trust/command preview dialog when saving a new project or launching an unapproved configuration for
the first time.

Derive service state from backend replies and transitions. Do not
independently simulate process status in the UI.

## 10. Error model

Use stable error categories: - `ConfigNotFound` - `ConfigParse` -
`ConfigValidation` - `ProjectNotTrusted` - `ExecutableNotFound` -
`WorkingDirectoryNotFound` - `SpawnFailed` - `DependencyFailed` -
`DependencyCycle` - `InvalidStateTransition` - `ProcessExited` -
`StopTimeout` - `ProcessCleanupFailed` - `LogReadFailed`

Errors should be actionable and safe to display. Avoid exposing secrets
from environment values.

## 11. Testing strategy

### Unit tests

-   TOML parsing and serialization round-trip.
-   Validation of IDs, paths, environment, and references.
-   Dependency topological sort and cycle detection.
-   State transition rules.
-   Error mapping.

### Windows integration tests

Use small test helper processes rather than real developer runtimes: -
Spawn and capture stdout/stderr. - Preserve argument boundaries,
including spaces and quotes. - Set working directory and environment
overrides. - Detect exit code and unexpected exit. - Stop a process and
its spawned child process. - Verify unrelated processes are untouched. -
Test timeout and forced cleanup. - Test rapid start/stop/restart
requests. - Test large output without deadlock or unbounded memory
growth.

### Frontend tests

-   Status rendering from backend events.
-   Log filtering and clearing.
-   Disabled/loading action states.
-   Stale event handling after project switch.

All process integration tests must run on Windows CI or a Windows
development environment because Job Object and process behavior are
platform-specific.

## 12. Build and packaging

Build the workspace with `cargo build --locked --release` on Windows MSVC.
Run `cargo test --workspace --locked` for backend and GPUI Kit tests.
See `README.md` for portable packaging and smoke verification.
