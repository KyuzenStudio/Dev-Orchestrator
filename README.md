# Dev Orchestrator

Native Windows x64 desktop launcher for local development processes. Keep up to eight project sessions running side by side. Opening a project never starts services. The first manual start can approve the configuration and launch the requested services in one click.

## Portable installation

Extract `Dev-Orchestrator-0.2.2-windows-x64.zip` and launch `dev-orchestrator.exe`. The UI runs natively without a developer toolchain or web server. Install the tools configured as services separately. Target: Windows 10/11 x64 with Direct3D 11, DirectWrite, Windows ICU (`icuuc.dll`) and the Microsoft Visual C++ v14 x64 runtime (`VCRUNTIME140.dll`). The portable package is unsigned and does not install runtimes. Tested locally on Windows 11, not on a clean OS or Windows 10.

## Run and build

Use rustup on Windows x64 MSVC, Visual Studio C++ build tools and the Windows SDK including `rc.exe`. The workspace pins Rust 1.101.0 (1.99 lacks APIs required by GPUI), GPUI Kit 1.1.0 and its GPUI 0.3.0 backend. Run from the repository root:

```powershell
cargo run --locked -p dev-orchestrator
cargo build --locked --release -p dev-orchestrator
./scripts/package.ps1
./scripts/smoke.ps1 -Archive ./target/Dev-Orchestrator-0.2.2-windows-x64.zip
```

The executable is `target/release/dev-orchestrator.exe`. The build embeds `apps/desktop/assets/icon.ico` and version resources. The scripts use PowerShell for packaging and verification only. Add `-CheckTray` on an interactive Windows desktop to hide the test window and simulate the tray restore callback. The smoke check uses a new temporary directory, isolated LOCALAPPDATA and a system-only PATH; it does not remove installed system runtimes. For clean-install acceptance, repeat on a separate Windows system without developer tooling, verify the runtime prerequisites, then exercise project creation, trust, start, logs, stop and shutdown using disposable services.

### GitHub Actions

Pushes to `main` check formatting, lint and run the tests without building a release package. A newer push cancels the previous check for that branch. Tag runs and manual runs are not canceled by branch pushes.

To build a package manually, open **Actions → Build Windows → Run workflow** and enable **Build the portable ZIP and updater EXE**. Leave it unchecked to run checks only. Pushes to matching version tags always build a package. Download the **Dev-Orchestrator-windows-x64** artifact for the portable ZIP and standalone updater EXE. Run the GUI smoke check locally on the extracted ZIP.

Successful runs cache the Cargo registry, Git dependencies and debug/release build outputs. Cache keys include the pinned toolchain, Cargo configuration, manifests, lockfiles and whether the run builds a release; fallback keys reuse compatible older outputs. The first run still builds from scratch. GitHub scopes tag caches to that tag, so new tags can reuse default-branch caches but not other tags' caches. A manual package build on `main` can warm the release cache for future tags.

Pushing a matching version tag (for example `v0.2.2`) also prepares a **draft** in GitHub Releases. Review and publish it manually. If you set the Actions repository variable `DEV_ORCHESTRATOR_RELEASE_REPO` to another `owner/repository`, the build targets that updater feed and skips the draft. Upload both files to that repository manually.

## Update the portable app

Install the first updater-enabled ZIP manually. In **Settings → App updates**, click **Check for updates**, then **Download update**. You can keep working during the download. Stop all services before clicking **Install update**. Close and reopen the app normally to run the new version. Updates do not touch projects, settings or runtimes. No automatic checks, background launches or administrator prompts. Debug builds only check for updates.

Keep the name `dev-orchestrator.exe` and use a writable folder. The previous version stays beside the app as `dev-orchestrator-<version>.backup.exe`. To roll back, close all instances, move the new executable out of the folder, then rename the backup to `dev-orchestrator.exe`. Remove old backups yourself after verifying the update.

### Publish updates

1. Use a public GitHub Releases repository you control. The default is `KyuzenStudio/Dev-Orchestrator`. For private source, create a separate public binary repository and set `$env:DEV_ORCHESTRATOR_RELEASE_REPO = 'owner/public-releases'` **before building the first distributable and every subsequent build**. The app does not use GitHub tokens. A private or unpublished release may return 404.
2. Increase the workspace version in `Cargo.toml`, refresh `Cargo.lock` with `cargo check --workspace`, run the tests, package and smoke check. Upload **both** the portable ZIP and the raw `target/release/dev-orchestrator.exe` without renaming it. Publish as the latest stable release with a matching tag such as `v0.2.2`. A Git push alone is not a release.
3. Check from an older portable build. The updater requires a SHA-256 digest in the GitHub asset metadata and an x64 executable up to 96 MiB. The digest checks integrity, not publisher identity: protect the publishing account and repository. The executable is unsigned.

## Open a project

**Using the form:** Choose **New configuration**, select a folder, and confirm the project name. Click **Add Service** and fill in the required fields. For example, enter **Frontend** as the name, **web** as the ID, **bun** as the program, and **fe** as the working directory. Click **Add argument** twice and enter **run** and **dev** separately. Click **Add to draft**, repeat for other services, then **Save**. Nothing starts automatically.

For an existing project, stop services before using **Configure** or **Add Service**. Editing a service ID also updates its dependents. Use **Edit TOML** for advanced edits or multiline values; **Use form** returns to the form. Environment values are masked in the form, not encrypted in the file.

**Duplicate a service:** In **Configure**, select **Duplicate** beside the service. Review the new name and ID, ports, arguments, dependencies and environment values. Choose **Add to draft**, then **Save**. Cancel discards just the copy.

**Stop & Switch:** Click another project in the sidebar while services are running. Confirm the destination or press Esc to cancel. The app checks the destination before stopping the current services. If the destination changes during shutdown, the current dashboard stays open with its services stopped. A successful switch never starts the new project's services.

On the welcome screen, press **Ctrl+O** to open a folder, **Ctrl+N** to create a configuration, or **Ctrl+,** for Settings. Click a recent project or use **Ctrl+1** through **Ctrl+9** in list order. Hover for the folder path or right-click to remove an entry. After opening a project, **Ctrl+O** opens the sidebar's Add project dialog. Hover over a service name for the full executable and working directory. In **Settings → Services**, toggle **Compact rows** for this window. Use **Ctrl+F** in Settings to search all categories. **Esc** clears the search first, then returns to the previous screen.

In **Settings → General → On startup**, choose **Welcome** (default) or **Last project**. The choice is saved on this computer and takes effect the next time the app opens. Reopening a project does not run services or change the sidebar order. If the project was removed or cannot be loaded, the app shows Welcome instead.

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

## Profiles, checks and tasks

In **Configure**, use **Detect services** to suggest commands from package.json, bun.lock, .csproj, Properties/launchSettings.json, Cargo.toml, go.mod, pyproject.toml or artisan. Detection looks up to three subdirectories deep, skips build folders and reparse points, and stops after 2,048 entries or 32 suggestions. It reads small manifests, never runs scripts. **Templates** also offers editable presets. Check the working directory, arguments and installed executable before saving; a suggested command is not a guarantee the project supports it.

The service form and TOML support these optional fields inside each `[[services]]` block, before `[services.env]`:

```toml
profiles = ["Full stack", "Backend only"]
readiness = "http://localhost:5210/health"
startup_timeout_ms = 15000
restart_limit = 3
```

- **Profiles** are case-sensitive names shared by services. Select one beside Start to preview all included IDs in startup order (including dependencies). Services at the same stage can start together. Start all ignores profile membership.
- **Readiness** defaults to unchecked. Choose one check: HTTP(S) GET returning 2xx, `tcp://127.0.0.1:6379` accepting a connection, or `log:CONNECTED:` matching a case-sensitive literal in new stdout/stderr lines. Network checks require loopback with an explicit port and do not follow redirects. Use a read-only endpoint without credentials or query parameters. Startup timeout applies separately to spawning and to the check. A timed-out process stays owned and stoppable; its dependents do not launch. Cancel start skips remaining launches, not already started processes. Checks run only during startup, not continuously.
- **Port conflicts** use the Windows TCP listener list for a configured endpoint, or the probe address if there is no endpoint. Copy the warning with owner PID, go Back or Start anyway. No other process is stopped. This is a point-in-time warning, not a reservation. A probe can reach another listener if you override a conflict.
- **Auto restart** defaults to 0. Choose 1–10 retries per manual run after an unexpected exit, with delays of 1, 2, 4, 8, 16 and then 32 seconds. Stop cancels recovery. A changed configuration or occupied port blocks recovery. An explicit start begins a new retry budget.
- **Quick task** (`task = true`) runs separately with its own Start button. Exit code 0 means Succeeded. It can require services, but cannot be a dependency, join a profile, retry or use readiness checks. Start all skips tasks. Stop all also stops unfinished tasks.

## Working across projects

Choose **Keep running** when switching to another registered project. The sidebar shows background activity. Select a running project to return to its own jobs and bounded output history. Stop all affects only the selected project. Exit shuts down **every** session. Switching never starts a project. Each configuration requires its own approval.

Press **Ctrl+Shift+P** on Welcome or the dashboard. Type to filter commands, use Up/Down and Enter, or Esc to dismiss. Open **Errors** on the dashboard to see suggestions and jump to a relevant retained log line. Suggestions are based on text, not definitive diagnoses.

**Settings → General** saves the close policy (ask when work is active, hide to tray, or stop all and exit) and background failure notifications. Enable **Resource monitor** in **Settings → Services** for job statistics. Unsaved editor changes still require confirmation before exit. Click the tray icon to show the window; right-click for dashboard, start, restart, stop and exit. Project actions apply to the selected dashboard. Windows notification preferences may suppress alerts. CPU is per logical core (100% = one full core); private memory sums the currently accessible job members including children. If a member cannot be verified or the job has over 512 processes, private memory is unavailable rather than a partial sum. Rows also show peak job commit. Combined uptime adds the elapsed times of running services.

## Service addresses and console height

Drag the horizontal divider above the console toolbar up or down. The split stays in this window when you switch views.

Service rows show the first recognized address in each run's redacted stdout or stderr, e.g. .NET `Now listening on: https://localhost:7210` or Next.js `Local: http://localhost:3000`. Click the address to open the browser. **Copy address** copies just the host and port. This is not a readiness check or a port scan. Pausing or clearing the console does not clear the address. Stop or restart clears the detected value.

For a fixed address or a silent service, add one optional `endpoint` to its `[[services]]` block **before** `[services.env]`. This overrides detection and remains visible while stopped. It does not change the program's bind address.

- `endpoint = "http://127.0.0.1:3000"` or `endpoint = "https://localhost:7210"` for a web server.
- `endpoint = "tcp://127.0.0.1:6379"` for a Redis tunnel (copy only). Use the actual local forwarded port.

Use localhost, IPv4 or bracketed IPv6 with a port from 1 to 65535. Bare addresses default to HTTP. Wildcards `0.0.0.0` and `[::]` become loopback addresses. Paths, credentials, query strings and arbitrary hostnames are not supported.

## Operation and safety

Review executables, scripts and environment before trusting. This is not a sandbox. Services have your user permissions. An explicit shell executable such as `pwsh.exe` is a shell service: the shell can interpret its arguments as arbitrary code. No shell is inserted by the launcher. Approval survives reloads and application restarts for the same project folder, exact TOML contents and resolved working directories. Even a comment change requires reapproval. Removing a project from the list forgets approval. Scripts, binaries and PATH are not fingerprinted. The app rechecks TOML contents before trust, start and restart. Stop all before editing or reloading. Save validates, checks for external changes and replaces via a same-directory temporary file. The raw editor can display secrets.

**Start All** runs dependencies first (four independent launches per batch). Failed dependencies block new dependents. Existing dependents are not stopped when a prerequisite exits. Individual start also starts prerequisites. Stop active direct dependents before stopping or restarting their prerequisite. Zero exit without a stop request is Exited; nonzero is Failed.

**Stop All** works in reverse dependency order. Processes start suspended and join separate kill-on-close Windows Job Objects before resuming. Stop sends EOF on stdin. Services that ignore EOF are forcibly terminated with their job after the timeout. Job closure cleans up remaining children. By default, closing with active services offers stop-and-exit or cancel.

The console drains both pipes concurrently, flushes partial lines at EOF and skips lines over 8 KiB. It retains up to 1,000 lines or 512 KiB of text, whichever comes first. Clear hides earlier lines for this view. Logs are not persisted. Configured environment values and common sensitive inherited values are masked literally in process output. This cannot protect transformed values or arbitrary secrets printed by programs. Avoid secrets in arguments: previews display them.

Console colors follow messages, not pipes. SSHCON `CONNECTING` is blue, `CONNECTED` green, `RECONNECTING` amber and `TARGET DOWN` red. Click rows to select, then copy. With nothing selected, Copy uses the filtered view. Timestamps are UTC. Display and copy omit ANSI color escapes. Colors do not affect process state.

## Verification

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Tests use controlled Rust helper processes and GPUI Kit test windows. See `docs/ARCHITECTURE.md` and `docs/UI_SPEC.md` in the source workspace.
