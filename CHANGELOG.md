# Changelog

## Unreleased

### Changed

- Cache Rust dependencies and build outputs in Windows CI. Branch pushes run formatting, lint and tests; release packaging runs only for tags or an explicit manual request. New branch pushes cancel outdated checks without canceling tag or manual runs.

## v0.2.2 — Release

### Added

- Duplicate a service in Configure, review its settings and add it to the draft with a unique ID. The original service stays unchanged.
- Select another project while services are running and confirm Stop & Switch. The app checks the destination before stopping the current services and opens the new dashboard without starting anything.
- Keep up to eight projects running with independent trust, processes, logs and controls. Exit stops every session.
- Select named run profiles with a dependency preview. Configure optional loopback HTTP(S), TCP or log readiness checks and bounded automatic retries.
- Review occupied TCP ports with owner PIDs before launch. Copy details, cancel or continue without terminating the listener.
- Set a close policy, control the active dashboard from the Windows tray and opt into background failure notifications.
- Monitor job CPU, current private memory, peak committed memory and uptime. Open the error center for suggestions and links to output.
- Add manual quick tasks, review detected service suggestions or use editable stack templates.
- Search actions with Ctrl+Shift+P on Welcome and the dashboard.

### Changed

- Workspace settings now groups options by category, with searchable rows, clearer descriptions, switches and dropdowns. Press Ctrl+F to search across categories.

## v0.2.1 — 2026-12-29

### Added

- Choose Welcome or Last project in Settings → Startup. Reopening a project never starts its services. If the project is unavailable, the app returns to Welcome.

### Fixed

- The Stop all and Stop and exit dialogs now center over the entire window. Services and output remain visible behind the dimmed overlay, and the dashboard shows shutdown progress after confirmation.

## v0.2.0 — 2026-12-28

### Added

- Open recent projects from Welcome, pin favorites and reorder the sidebar. Opening a project no longer moves it to the top.
- Create projects and add services with forms, or edit TOML with inline validation and navigation to errors.
- Remember approval for unchanged project configurations and continue the requested start after approval.
- Resize the log panel, filter and search output, pause scrolling, and copy selected lines. Open or copy service addresses from the dashboard.
- Choose compact service rows and check for updates in Settings. Windows releases support portable ZIP installation and in-app updates with a backup.

### Changed

- Replaced the web-based interface with a native Rust and GPUI desktop application. Rendering no longer requires WebView2 or a local development server.
- Independent services stop in parallel, while dependencies wait for their dependents to stop.

## v0.1.0 — Prototype

### Added

- Configure local Windows services, arguments, working directories, environment variables and dependencies in `dev-orchestrator.toml`.
- Review commands before running them, start or stop the whole project, and start, stop or restart individual services.
- Monitor process states and view live standard output and error logs by service.
