# Agent Instructions --- Dev Orchestrator

This file defines working rules for coding agents and contributors.

## 1. Product context

Dev Orchestrator is a Windows-first local development process
orchestrator built with Rust, GPUI and GPUI Kit. It
launches native Windows processes directly. It is not Docker, a
container runtime, a VM manager, or a remote deployment tool.

The initial user workflow is project-based and manual: open a project,
inspect its configured services, press Start, monitor logs, and stop
services when finished.

Read `docs/ARCHITECTURE.md`, `docs/UI_SPEC.md`, `PRD.md` and `SPEC.md`
before making architectural changes.
The root workspace and Cargo.lock are the native product. If
these documents conflict, do not guess: identify the conflict and
propose a correction.

## 2. Non-negotiable engineering rules

-   Keep process management in orchestrator-platform, orchestration in
    orchestrator-app, and validation and lifecycle types in orchestrator-core.
-   Keep UI components focused on presentation and user interaction.
-   Use typed in-process requests, replies and transitions. Never share a
    lossy output queue with lifecycle events.
-   Use TOML for project configuration.
-   Treat configuration as untrusted input until validated and trusted
    by the user.
-   Execute native programs with an executable plus an argument vector.
-   Never join arguments into a shell command string.
-   Never invoke PowerShell or `cmd.exe` implicitly.
-   Never kill a process by PID alone or by executable image name.
-   Prefer owned process handles and Windows Job Objects for
    process-tree cleanup.
-   Do not request administrator privileges unless a separately approved
    feature truly requires them.
-   Do not log environment-variable secrets.
-   Do not claim a process is application-ready merely because it was
    spawned.
-   Do not auto-start projects when the application opens.

## 3. Development workflow

Before implementation: 1. Inspect the existing repository and current
toolchain. 2. Read the relevant sections of `PRD.md` and `SPEC.md`. 3.
Identify the smallest vertical slice that can be completed safely. 4.
State assumptions and any specification gaps before changing
architecture.

Update the root `CHANGELOG.md` in the same change whenever a user-facing
feature is added, changed or removed, or a bug is fixed. Write concise
English entries under Added, Changed, Removed or Fixed in the newest
unreleased version, newest version first. Preserve released history and
only add a release date when the version is published.

While implementing: - Make focused changes; avoid unrelated refactors. -
Keep Rust modules organized by responsibility. - Prefer explicit types
and enums over stringly typed state. - Keep lifecycle transitions
centralized and testable. - Avoid blocking the async/runtime thread with
long-running process waits or pipe reads. - Read stdout and stderr
concurrently. - Ensure cancellation and application shutdown paths are
handled. - Use stable error codes and user-facing messages. - Add tests
with every behavior change. - Do not introduce a dependency without
explaining why it is needed.

Before finishing: - Run formatting, linting, unit tests, and relevant
Windows integration tests. - Report exact commands run and their
outcomes. - Identify tests not run and why. - Summarize changed files
and remaining risks. - Never claim a test passed if it was not executed.

## 4. Process safety checklist

For any process-related change, verify: - \[ \] Executable and arguments
remain separate. - \[ \] Working directory is resolved and validated. -
\[ \] Environment overrides are applied without leaking secrets. - \[ \]
stdout and stderr cannot deadlock the child. - \[ \] Unexpected exits
update service state. - \[ \] Start/stop/restart races are serialized. -
\[ \] Process handles remain owned for the correct lifetime. - \[ \]
Child-process cleanup does not affect unrelated processes. - \[ \] Stop
timeout and forced termination are observable. - \[ \] Application exit
behavior does not silently leave unmanaged processes.

## 5. Configuration rules

-   Configuration filename: `dev-orchestrator.toml`.
-   Include a schema version.
-   Reject duplicate service IDs and unknown dependency IDs.
-   Reject dependency cycles.
-   Resolve relative working directories against the configuration's
    project root.
-   Never silently repair invalid configuration.
-   Keep parsing, validation, and runtime state separate.
-   Add round-trip tests whenever the schema or serializer changes.
-   Preserve unknown fields only if an explicit forward-compatibility
    policy is implemented; otherwise report unsupported schema versions
    clearly.

## 6. Frontend rules

-   Use GPUI Kit components and the pinned toolchain. Use `cargo run` at root.
-   Keep backend runtime state authoritative.
-   Reject other sessions' events. Do not run filesystem operations or
    process waits on the rendering thread. Use weak view references.
-   Unsubscribe event listeners when components or project sessions are
    disposed.
-   Handle loading, empty, error, and stale-event states.
-   Do not use mock process states in production paths.
-   The MVP integrated terminal is a log viewer, not a full interactive
    shell or PTY.
-   Make primary controls keyboard-accessible and provide clear
    disabled/loading states.

## 7. Testing requirements

Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets
--locked -- -D warnings`, and `cargo test --workspace --locked` on Windows
MSVC. Package with `./scripts/package.ps1`; smoke test the resulting ZIP
with `./scripts/smoke.ps1 -Archive <path>`. Do not confuse that local check
with verification on a clean OS. Keep regression tests with their Rust crates.

At minimum, add tests for: - TOML parse/serialize round-trip. - Invalid
configuration and dependency cycles. - Deterministic dependency
ordering. - Valid and invalid lifecycle transitions. - Argument
boundaries and paths containing spaces. - stdout/stderr capture and
process exit. - Child-process cleanup on Windows. - Rapid lifecycle
operations and unexpected exit. - Bounded log buffering. - Frontend
event subscription cleanup and stale event handling.

Use controlled helper executables for process tests. Do not make tests
depend on a developer's globally installed Redis, Ngrok, Bun, or .NET
SDK.

## 8. Scope discipline

Do not add these to the MVP unless explicitly requested: - Docker or
container support. - Remote orchestration. - Automatic runtime
installation. - Global cross-project service pools. - Cloud sync or team
accounts. - Secrets vault. - Full terminal emulation/PTY and interactive
stdin. - Automatic project startup. - Plugin marketplace.

When a feature is deferred, document it rather than partially
implementing it.

## 9. Definition of done

A task is done only when: - The implementation matches the agreed
specification. - Relevant tests are added and pass. - Errors are handled
and surfaced clearly. - No unrelated files or behavior were changed. -
Formatting and lint checks pass. - Documentation is updated where
behavior or configuration changed. - The final report states what was
tested and what remains unverified.
