# Dev Orchestrator

Native Windows x64 desktop launcher for local development processes. Register multiple project folders, manage one active session at a time. Opening a project never starts services. The first manual start can approve the configuration and launch the requested services in one click.

## Portable installation

Extract `Dev-Orchestrator-0.2.0-windows-x64.zip` and launch `dev-orchestrator.exe`. The UI runs natively without a developer toolchain or web server. Install the tools configured as services separately. Target: Windows 10/11 x64 with Direct3D 11, DirectWrite, Windows ICU (`icuuc.dll`) and the Microsoft Visual C++ v14 x64 runtime (`VCRUNTIME140.dll`). The portable package is unsigned and does not install runtimes. Tested locally on Windows 11, not on a clean OS or Windows 10.

## Run and build

Use rustup on Windows x64 MSVC, Visual Studio C++ build tools and the Windows SDK including `rc.exe`. The workspace pins Rust 1.101.0 (1.99 lacks APIs required by GPUI), GPUI Kit 1.1.0 and its GPUI 0.3.0 backend. Run from the repository root:

```powershell
cargo run --locked -p dev-orchestrator
cargo build --locked --release -p dev-orchestrator
./scripts/package.ps1
./scripts/smoke.ps1 -Archive ./target/Dev-Orchestrator-0.2.0-windows-x64.zip
```

The executable is `target/release/dev-orchestrator.exe`. The build embeds `apps/desktop/assets/icon.ico` and version resources. The scripts use PowerShell for packaging and verification only. The smoke check uses a new temporary directory, isolated LOCALAPPDATA and a system-only PATH; it does not remove installed system runtimes. For clean-install acceptance, repeat on a separate Windows system without developer tooling, verify the runtime prerequisites, then exercise project creation, trust, start, logs, stop and shutdown using disposable services.

## Open a project

On the welcome screen, press **Ctrl+O** to open a folder, **Ctrl+N** to create a configuration, or **Ctrl+,** for Settings. Click a recent project or use **Ctrl+1** through **Ctrl+9** in list order. Hover for the folder path or right-click to remove an entry. After opening a project, **Ctrl+O** opens the sidebar's Add project dialog. Hover over a service name for the full executable and working directory. Open **Settings** with **Ctrl+,** to switch to compact rows.

Choose **Open folder** for an existing `dev-orchestrator.toml` or **New configuration** for a new file. Fill in the executable, validate and save. Review the commands and choose **Trust only** or **Trust & start all**. To start a single service instead, go back and press its Start button. For an existing project, the first Start or Start all asks for approval and continues the selected launch without a second click. Approval covers the whole configuration, but starting one service only includes its dependencies. Names, paths and approved fingerprints are stored in `%LOCALAPPDATA%\DevOrchestrator\projects.toml`. Removing an entry never deletes the project. Example for an existing .NET backend and Bun frontend:

```toml
version = 1
name = "WebTopup"

[[services]]
id = "api"
name = "Backend"
program = "dotnet"
args = ["watch", "run"]
cwd = "backend"
startup_timeout_ms = 30000
shutdown_timeout_ms = 5000

[services.env]
ASPNETCORE_ENVIRONMENT = "Development"

[[services]]
id = "web"
name = "Frontend"
program = "bun"
args = ["run", "dev"]
cwd = "frontend"
depends_on = ["api"]
```

- Required: `version = 1`, project `name`, 1–64 services with unique `id`, `name` and `program`. IDs use 1–64 ASCII letters, digits, dots, underscores or hyphens. Use UTF-8, up to 256 KiB. Unknown fields are rejected.
- `cwd` defaults to the project root. Relative directories and explicit relative executable paths resolve from that root. Bare names use Windows executable lookup. For reproducible execution use an absolute `.exe` path, e.g. `program = 'C:\Tools\My Server\server.exe'`.
- `args` and `depends_on` default to empty arrays. Use separate strings, not shell quoting. There is no shell interpolation, `.cmd` or `.bat` dispatch. `env` overrides inherited variables with strings. Put each `[services.env]` after its service fields.
- Timeouts are integers from 1 to 300000 ms. Defaults: 10000 for process creation, 5000 for shutdown. **Running** means a process exists, not that it is listening or healthy.
- Existing schema v1 files need no conversion. An empty `[project]` table is accepted. Services may include a `description`. Bare executable availability is checked at spawn.

## Service addresses and console height

Drag the horizontal divider above the console toolbar up or down. The split stays in this window when you switch views.

Service rows show the first recognized address in each run's redacted stdout or stderr, e.g. .NET `Now listening on: https://localhost:7210` or Next.js `Local: http://localhost:3000`. Click the address to open the browser. **Copy address** copies just the host and port. This is not a readiness check or a port scan. Pausing or clearing the console does not clear the address. Stop or restart clears the detected value.

For a fixed address or a silent service, add one optional `endpoint` to its `[[services]]` block **before** `[services.env]`. This overrides detection and remains visible while stopped. It does not change the program's bind address.

- `endpoint = "http://127.0.0.1:3000"` or `endpoint = "https://localhost:7210"` for a web server.
- `endpoint = "tcp://127.0.0.1:6379"` for a Redis tunnel (copy only). Use the actual local forwarded port.

Use localhost, IPv4 or bracketed IPv6 with a port from 1 to 65535. Bare addresses default to HTTP. Wildcards `0.0.0.0` and `[::]` become loopback addresses. Paths, credentials, query strings and arbitrary hostnames are not supported.

## Operation and safety

Review executables, scripts and environment before trusting. This is not a sandbox. Services have your user permissions. An explicit shell executable such as `pwsh.exe` is a shell service: the shell can interpret its arguments as arbitrary code. No shell is inserted by the launcher. Approval survives reloads and application restarts for the same project folder, exact TOML contents and resolved working directories. Even a comment change requires reapproval. Removing a project from the list forgets approval. Scripts, binaries and PATH are not fingerprinted. The app rechecks TOML contents before trust, start and restart. Stop all before switching, editing or reloading. Save validates, checks for external changes and replaces via a same-directory temporary file. The raw editor can display secrets.

**Start All** runs dependencies first (four independent launches per batch). Failed dependencies block new dependents. Existing dependents are not stopped when a prerequisite exits. Individual start also starts prerequisites. Stop active direct dependents before stopping or restarting their prerequisite. Zero exit without a stop request is Exited; nonzero is Failed.

**Stop All** works in reverse dependency order. Processes start suspended and join separate kill-on-close Windows Job Objects before resuming. Stop sends EOF on stdin. Services that ignore EOF are forcibly terminated with their job after the timeout. Job closure cleans up remaining children. Closing with active services offers stop-and-exit or cancel.

The console drains both pipes concurrently, flushes partial lines at EOF and skips lines over 8 KiB. It retains up to 1,000 lines or 512 KiB of text, whichever comes first. Clear hides earlier lines for this view. Logs are not persisted. Configured environment values and common sensitive inherited values are masked literally in process output. This cannot protect transformed values or arbitrary secrets printed by programs. Avoid secrets in arguments: previews display them.

Console colors follow messages, not pipes. SSHCON `CONNECTING` is blue, `CONNECTED` green, `RECONNECTING` amber and `TARGET DOWN` red. Click rows to select, then copy. With nothing selected, Copy uses the filtered view. Timestamps are UTC. Display and copy omit ANSI color escapes. Colors do not affect process state.

## Verification

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Tests use controlled Rust helper processes and GPUI Kit test windows. See `docs/ARCHITECTURE.md` and `docs/UI_SPEC.md` in the source workspace.
