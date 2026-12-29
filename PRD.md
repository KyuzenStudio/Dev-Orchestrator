# Product Requirements Document --- Dev Orchestrator

**Version:** 0.2.0\
**Platform:** Windows desktop\
**Application framework:** Rust, GPUI and GPUI Kit\
**Product codename:** Dev Orchestrator (working title)

## 1. Product summary

Dev Orchestrator is a Windows desktop application that helps developers
start, stop, monitor, and inspect the local processes required by a
development project from one place.

A project may contain multiple services---for example, an ASP.NET Core
backend, a Bun/Next.js frontend, Redis, and an Ngrok tunnel. The
application launches those programs directly on the host Windows
installation. It does not create containers, virtual machines, or a
bundled operating system.

The primary interaction is: open a project, press **Start All**, work
while services run, inspect logs in the integrated terminal, then press
**Stop All**.

## 2. Problem statement

Starting a multi-service project manually is repetitive and error-prone.
Developers must open several terminals, navigate to different working
directories, remember commands and environment variables, start
dependencies in the correct order, and later find and stop every
process.

Dev Orchestrator centralizes this workflow while preserving the native
host environment and each tool's normal behavior.

## 3. Goals

-   Start and stop all configured services for a project.
-   Start, stop, and restart an individual service.
-   Run commands as native Windows processes under the current user's
    permissions.
-   Show stdout and stderr live in an integrated terminal/log panel.
-   Make each service's executable, arguments, working directory, and
    environment explicit.
-   Support service dependencies and predictable startup ordering.
-   Detect process exits and communicate failures clearly.
-   Keep project configuration portable and human-editable using TOML.
-   Require manual user action to start a project; do not auto-start
    projects on application launch.

## 4. Non-goals for the MVP

-   Docker/container/image/VM management.
-   Installing or updating runtimes such as .NET, Bun, Node.js, Redis,
    or Ngrok.
-   Running services as Windows services or elevated/system accounts.
-   Remote server orchestration.
-   Cloud deployment, CI/CD, or production process supervision.
-   A general-purpose interactive shell replacement.
-   Automatically discovering every tool installed on the machine.
-   Secret vault, team synchronization, or shared cloud configuration.
-   Cross-platform support in the first release; Windows is the initial
    target.

## 5. Target user and primary use case

**Target user:** A developer working on one or more local projects that
require multiple concurrently running processes.

**Primary use case:** A developer opens the WebTopup project and starts
Backend, Frontend, Redis, and Ngrok with one action. The application
shows each service's state and streams its output. The developer can
restart a failed service or stop the entire project without hunting for
terminal windows.

## 6. Product principles

1.  **Host-native execution:** commands run on Windows, not inside a
    container or VM.
2.  **Explicit configuration:** no hidden command rewriting or implicit
    runtime installation.
3.  **Safe process ownership:** the app tracks processes it starts and
    avoids terminating unrelated processes.
4.  **Observable behavior:** every service has a visible state and log
    stream.
5.  **Predictable lifecycle:** dependencies start before dependents;
    shutdown reverses that order.
6.  **User control:** starting is manual and stopping is explicit, with
    clear feedback.

## 7. MVP functional requirements

### Project management

-   Create/open a project from a user-selected directory.
-   Store project configuration in a project-level
    `dev-orchestrator.toml` file.
-   Validate configuration before starting.
-   Display project name and configured services.
-   Never silently overwrite an existing configuration file.

### Service configuration

Each service supports: - Stable identifier and display name. -
Executable/program. - Argument list (each argument is a separate
value). - Working directory, resolved relative to the project root when
relative. - Environment-variable overrides. - Optional dependencies on
other service IDs. - Optional startup and shutdown timeouts. - Optional
readiness check, initially limited to process-start/readiness policy
defined in the technical specification.

### Lifecycle

-   Start one service.
-   Stop one service.
-   Restart one service.
-   Start all services in dependency order.
-   Stop all services in reverse dependency order.
-   Prevent duplicate starts for a service already starting or running.
-   Report spawn errors, non-zero exits, timeouts, and dependency
    failures.
-   If a dependency fails to start, do not start its dependents.

### Integrated terminal and logs

-   Stream stdout and stderr from each managed process.
-   Label output by service and stream.
-   Preserve output while the project session is open.
-   Allow clearing the visible log buffer without affecting the process.
-   Support basic text selection and copy.
-   Distinguish process lifecycle messages from process output.

### Monitoring

-   Show `Stopped`, `Starting`, `Running`, `Stopping`, and `Failed`
    states.
-   Show PID and start time when available. Keep exit codes in diagnostics, not in the status column.
-   Detect unexpected process exit.
-   Do not infer that a service is healthy merely because its process
    exists.

## 8. UX requirements

-   The project dashboard is the default view after opening a project.
-   **Start All** and **Stop All** are prominent, with state-aware
    disabled/loading behavior.
-   Each service has individual Start/Stop/Restart actions.
-   The integrated terminal can filter by service and stdout/stderr.
-   Configuration errors identify the service and field where possible.
-   Destructive actions and process-tree termination must be clearly
    communicated.
-   Keyboard navigation and accessible labels are required for primary
    controls.

## 9. Security and trust requirements

-   Project files contain executable commands and must be treated as
    trusted code.
-   When saving a new project or first running an unapproved configuration, show the
    configured commands and ask the user to trust/confirm before
    executing them. Remember approval locally for the unchanged configuration. An explicit trust-and-start confirmation continues the selected operation.
-   Never execute TOML values through string concatenation into
    `cmd.exe` or PowerShell.
-   Use executable plus argument-vector process creation.
-   Do not request administrator privileges by default.
-   Do not log environment-variable values that may contain secrets.
-   Do not persist secrets in generated diagnostics.
-   Do not terminate processes based only on a PID found in stale
    configuration or unrelated system state.

## 10. Success criteria

The MVP is successful when a developer can: - Configure a project with
at least four services. - Start all services with one action and see
accurate per-service states. - See stdout/stderr without opening
separate terminal windows. - Stop all processes the application
launched, including their owned child processes where supported. -
Recover from an invalid command, failed dependency, and unexpected
process exit with actionable feedback. - Close and reopen the
application without accidentally starting services.

## 11. Risks and mitigations

  -----------------------------------------------------------------------
  Risk                                Mitigation
  ----------------------------------- -----------------------------------
  Child processes survive after       Use Windows Job Objects and test
  stopping a service                  process-tree cleanup

  PID reuse causes unrelated process  Retain process handles; never use
  termination                         PID alone as ownership proof

  Shell quoting differs across tools  Pass executable and arguments
                                      separately; document
                                      shell-dependent commands

  A process starts but is not ready   Separate process state from
                                      readiness; add explicit readiness
                                      checks in a later increment

  Huge log output consumes memory     Bounded in-memory log buffer with
                                      dropped-line indication

  Malicious project configuration     Trust prompt, visible command
                                      preview, no implicit shell
                                      execution
  -----------------------------------------------------------------------

## 12. Release scope

**MVP:** Windows-native GPUI application with GPUI Kit components,
Rust process manager, TOML project configuration, project-based
service definitions, integrated log terminal, dependency ordering, and
manual startup.

**v0.2.2:** optional explicit readiness checks, named run profiles, port
warnings, supervised recovery, Windows tray and notifications, job metrics,
failure guidance, quick tasks, service detection and presets, keyboard
commands and simultaneous isolated projects. Initial startup stays manual.

**Later candidates:** environment-file
support, log export, service groups, global shared services, runtime
detection, and macOS/Linux support.
