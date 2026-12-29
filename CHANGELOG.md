# Changelog

## v0.2.1 — Unreleased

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
