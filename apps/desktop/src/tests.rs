use crate::{
    app::{Intent, Page, Workspace},
    console::{BLUE, Console, ERROR, SUCCESS, WARNING},
};
use gpui_kit::Focusable;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Entity, TestAppContext, Window, base::Root, px, size,
    test::TestWindowExt,
};
use orchestrator_app::{Client, Output, logs::Line};
use orchestrator_core::{Status, Stream, config::FILE};
use std::{io::Read, time::Duration};

#[test]
fn helper() {
    if std::env::var("ORCHESTRATOR_UI_TEST").as_deref() == Ok("exit") {
        std::process::exit(27);
    }
    if std::env::var_os("ORCHESTRATOR_UI_TEST").is_some() {
        println!("Listening on: https://127.0.0.1:7210");
        eprintln!("sshcon: CONNECTED: ready");
        std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
    }
}

#[test]
fn service_output_is_not_rewritten_as_a_system_warning() {
    let mut console = Console::default();
    let text = "ConfigValidation: example from the service";
    let lines = [
        (Stream::Stdout, text),
        (Stream::Stderr, text),
        (
            Stream::System,
            "Stopped unexpectedly. Check the service output before restarting.",
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (stream, message))| Line {
        seq: index as u64 + 1,
        timestamp: 0,
        service: "test".into(),
        stream,
        text: message.into(),
    })
    .collect();
    console.append(Output {
        session: 1,
        dropped: 0,
        lines,
    });
    let rows = console.visible("");
    assert_eq!(rows[0].line.text, text);
    assert_eq!(rows[1].line.text, text);
    assert_eq!(rows[2].color(), ERROR);
}

#[test]
fn log_color_filter_selection_and_clear() {
    let mut console = Console::default();
    let lines = [
        "sshcon: CONNECTING: auth",
        "sshcon: CONNECTED: ready",
        "sshcon: RECONNECTING: connection refused",
        "[21:26:33] [ERROR] invalid",
        "\x1b[32m✓ Ready\x1b[0m",
    ]
    .iter()
    .enumerate()
    .map(|(index, text)| Line {
        seq: index as u64 + 1,
        timestamp: 0,
        service: "tunnel".into(),
        stream: Stream::Stderr,
        text: text.to_string(),
    })
    .collect();
    console.append(Output {
        session: 1,
        dropped: 0,
        lines,
    });
    assert_eq!(
        console
            .visible("")
            .iter()
            .map(|row| row.color())
            .collect::<Vec<_>>(),
        [BLUE, SUCCESS, WARNING, ERROR, SUCCESS]
    );
    assert_eq!(console.visible("ready").len(), 2);
    console.selected.insert(2);
    assert_eq!(console.copy("").lines().count(), 1);
    console.stream = Some(Stream::System);
    assert!(console.visible("").is_empty());
    console.clear();
    console.stream = None;
    assert!(console.visible("").is_empty());
}

fn mount(
    cx: &mut TestAppContext,
    directory: &std::path::Path,
) -> (AnyWindowHandle, Entity<Workspace>) {
    mount_at(cx, directory, 1240., 810.)
}

fn mount_at(
    cx: &mut TestAppContext,
    directory: &std::path::Path,
    width: f32,
    height: f32,
) -> (AnyWindowHandle, Entity<Workspace>) {
    cx.update(gpui_kit::init);
    let mut content = None;
    let window = cx.open_window(size(px(width), px(height)), |window, cx| {
        let view =
            cx.new(|cx| Workspace::new(Client::connect(directory.join("catalog")), window, cx));
        content = Some(view.clone());
        Root::new(view, window, cx)
    });
    (window.into(), content.unwrap())
}

fn settle(view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    for _ in 0..500 {
        let idle = view.update(cx, |view, cx| {
            view.poll(window, cx);
            view.pending.is_none()
        });
        if idle {
            window.draw(cx).clear(cx);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("Worker operation timed out");
}

#[gpui_kit::test]
fn editor_analyzes_unsaved_changes_and_jumps_to_the_error(cx: &mut TestAppContext) {
    use gpui_kit::base::input::{DiagnosticSeverity, Position};

    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(FILE);
    let config =
        "version = 1\nname = 'Demo'\n\n[[services]]\nid = 'app'\nname = 'App'\nprogram = \"\"\n";
    std::fs::write(&file, config).unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        let editor = view.read(cx).editor.clone();
        let entry = editor
            .read(cx)
            .diagnostics()
            .unwrap()
            .iter()
            .next()
            .unwrap();
        assert_eq!(entry.severity, DiagnosticSeverity::Error);
        assert_eq!(&config[entry.range.clone()], "program = \"\"");
        assert!(entry.message.contains("The program field is empty"));
        assert_eq!(
            window.find("config-errors").label(),
            Some("1 error · Line 7")
        );
        window.click("config-errors", cx);
        assert_eq!(editor.read(cx).cursor_position(), Position::new(6, 0));
        editor.update(cx, |input, cx| {
            input.set_cursor_position(Position::new(6, 11), window, cx)
        });
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "b u n");
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(view.read(cx).problem.is_none());
        let input = view.read(cx).editor.read(cx);
        assert!(input.value().contains("program = \"bun\""));
        assert!(input.diagnostics().unwrap().is_empty());
        assert!(window.try_find("config-errors").is_none());
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "backspace backspace backspace");
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(view.read(cx).problem.is_none());
        assert!(window.find("config-errors").visible());
        window.click("Discard & close", cx);
    })
    .unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), config);
}

#[gpui_kit::test]
fn explicit_validation_refreshes_filesystem_diagnostics(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let config = "version=1\nname='Demo'\n[[services]]\nid='app'\nname='App'\nprogram='demo'\ncwd='new-folder'";
    std::fs::write(directory.path().join(FILE), config).unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    std::fs::create_dir(directory.path().join("new-folder")).unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(
            window.find("config-errors").label(),
            Some("1 error · Line 7")
        );
        window.click("Validate", cx);
        settle(&view, window, cx);
        assert_eq!(view.read(cx).notice, "Valid configuration");
        assert!(window.try_find("config-errors").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn native_navigation_and_validation(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert!(window.find("Open folder").visible());
        assert_eq!(window.find("Settings").label(), Some("Settings"));
        assert!(window.try_find("Add project").is_none());
        assert!(window.find("New configuration").visible());
        assert!(window.try_find(("open-recent", 0usize)).is_none());
        window.click("Settings", cx);
        assert_eq!(view.read(cx).page, Page::Settings);
        window.click("Back", cx);
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "ctrl-,");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(view.read(cx).page, Page::Settings);
        window.click("Back", cx);
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "ctrl-n");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    std::fs::write(directory.path().join(FILE), "version = ?").unwrap();
    cx.simulate_keystrokes(handle, "ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![directory.path().into()]));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert_eq!(view.read(cx).page, Page::Editor);
        assert!(
            view.read(cx)
                .problem
                .as_ref()
                .unwrap()
                .starts_with("Line 1:")
        );
        assert!(
            view.read(cx)
                .editor
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        window.click("Validate", cx);
        settle(&view, window, cx);
        assert!(view.read(cx).problem.is_some());
        view.update(cx, |view, cx| view.editor.update(cx, |input, cx| input.set_value(
            "version=1\nname='Demo'\n[[services]]\nid='app'\nname='App'\nprogram=''", window, cx
        )));
        window.draw(cx).clear(cx);
        for action in ["Validate", "Save"] {
            window.click(action, cx);
            settle(&view, window, cx);
            let message = view.read(cx).problem.as_deref().unwrap();
            assert!(message.starts_with("Service 'app': The program field is empty"));
            assert!(message.contains("program = \"dotnet\""));
            assert_eq!(view.read(cx).page, Page::Editor);
        }
        view.update(cx,|view,cx|view.editor.update(cx,|input,cx|input.set_value("version=1\nname='Updated'\n[[services]]\nid='test'\nname='Test'\nprogram='unused'",window,cx)));
        window.draw(cx).clear(cx);
        window.click("Save",cx);
        settle(&view,window,cx);
        assert_eq!(view.read(cx).page,Page::Review(None));
        window.click("Trust only", cx);
        settle(&view, window, cx);
        assert_eq!(view.read(cx).page,Page::Home);
        assert_eq!(view.read(cx).dashboard.as_ref().unwrap().project.name,"Updated");
        assert!(view.read(cx).trusted && !view.read(cx).active());
        assert!(std::fs::read_to_string(directory.path().join(FILE)).unwrap().contains("Updated"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn sidebar_drag_and_pin_keep_the_active_project(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (handle, view) = mount(cx, directory.path());
    let order = |cx: &App| {
        view.read(cx)
            .projects
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>()
    };
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        for name in ["First", "Second", "Third"] {
            let folder = directory.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(
                folder.join(FILE),
                format!(
                    "version=1\nname='{name}'\n[[services]]\nid='app'\nname='App'\nprogram='unused'"
                ),
            )
            .unwrap();
            view.update(cx, |view, cx| view.handle(Intent::Open(folder), window, cx));
            settle(&view, window, cx);
        }
        window.click(("open-project", 2usize), cx);
        settle(&view, window, cx);
        assert_eq!(order(cx), ["Third", "Second", "First"]);
        let drag = |window: &mut Window, from: usize, to: usize, cx: &mut App| {
            let mut label = |index: usize| {
                let menu = window
                    .within(("project", index))
                    .find("project-menu")
                    .bounds();
                menu.center() - gpui_kit::point(px(84.), px(0.))
            };
            let start = label(from);
            let end = label(to);
            window.drag(start, end, cx);
            settle(&view, window, cx);
        };
        drag(window, 2, 0, cx);
        assert_eq!(order(cx), ["First", "Third", "Second"]);
        drag(window, 1, 2, cx);
        assert_eq!(order(cx), ["First", "Second", "Third"]);
        assert_eq!(
            view.read(cx).dashboard.as_ref().unwrap().project.name,
            "First"
        );
        window.within(("project", 2usize)).click("project-menu", cx);
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "down down enter");
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert_eq!(order(cx), ["Third", "First", "Second"]);
        assert!(view.read(cx).projects[0].pinned);
        assert_eq!(
            view.read(cx).dashboard.as_ref().unwrap().project.name,
            "First"
        );
        window.click(("open-project", 2usize), cx);
        settle(&view, window, cx);
        assert_eq!(order(cx), ["Third", "First", "Second"]);
        assert_eq!(
            view.read(cx).dashboard.as_ref().unwrap().project.name,
            "Second"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn sidebar_switch_confirms_then_stops_and_opens_a_clean_dashboard(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let helper = std::env::current_exe().unwrap();
    let destination = other.path().join(FILE);
    let valid =
        "version=1\nname='Destination'\n[[services]]\nid='app'\nname='App'\nprogram='unused'";
    std::fs::write(&destination, valid).unwrap();
    std::fs::write(directory.path().join(FILE), format!(
        "version=1\nname='Source'\n[[services]]\nid='app'\nname='Test service'\nprogram='{}'\nargs=['--exact','tests::helper','--nocapture']\n[services.env]\nORCHESTRATOR_UI_TEST='yes'",
        helper.display()
    )).unwrap();
    let (handle, view) = mount_at(cx, directory.path(), 1020., 680.);
    let target = ("open-project", 1usize);
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        for folder in [other.path(), directory.path()] {
            view.update(cx, |view, cx| {
                view.handle(Intent::Open(folder.into()), window, cx)
            });
            settle(&view, window, cx);
        }
        window.click("Start all", cx);
        window.click("Trust & start all", cx);
        settle(&view, window, cx);
        assert!(view.read(cx).active());
        window.click(target, cx);
        assert_modal_centered(window);
        assert!(matches!(&view.read(cx).page, Page::Switch {name, ..} if name == "Destination"));
        assert!(window.find("Stop & Switch").visible());
        window.click("Back", cx);
        assert_eq!(view.read(cx).page, Page::Home);
        assert!(view.read(cx).active());
        window.click(target, cx);
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "escape");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(view.read(cx).page, Page::Home);
        let pid = view.read(cx).states[0].pid.unwrap();
        std::fs::write(&destination, "invalid").unwrap();
        window.click(target, cx);
        window.click("Stop & Switch", cx);
        settle(&view, window, cx);
        assert!(
            view.read(cx)
                .problem
                .as_deref()
                .unwrap()
                .contains("Destination")
        );
        assert_eq!(view.read(cx).states[0].pid, Some(pid));
        std::fs::write(&destination, valid).unwrap();
        window.click("Pause", cx);
        window.click(target, cx);
        window.click("Stop & Switch", cx);
        assert_eq!(view.read(cx).page, Page::Home);
        assert!(window.try_find("Stop & Switch").is_none());
        assert!(view.read(cx).stop_progress().is_some());
        assert_eq!(window.find(target).disabled(), Some(true));
        settle(&view, window, cx);
        let workspace = view.read(cx);
        assert_eq!(
            workspace.dashboard.as_ref().unwrap().project.name,
            "Destination"
        );
        assert_eq!(workspace.states[0].status, Status::Stopped);
        assert!(workspace.problem.is_none() && workspace.stop_progress().is_none());
        assert!(!workspace.trusted && !workspace.active() && !workspace.console.paused);
        assert!(workspace.console.visible("").is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn welcome_opens_recent_projects_without_starting_services(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let catalog = directory.path().join("catalog");
    std::fs::create_dir(&catalog).unwrap();
    let mut entries = String::new();
    for index in 1..=10 {
        let folder = directory.path().join(format!("Workspace {index}"));
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join(FILE), format!("version=1\nname='Demo {index}'\n[[services]]\nid='app'\nname='App'\nprogram='unused'")).unwrap();
        entries.push_str(&format!(
            "[[projects]]\nname='Demo {index}'\nroot='{}'\n",
            folder.display()
        ));
    }
    for expected in [1, 9] {
        std::fs::write(catalog.join("projects.toml"), &entries).unwrap();
        let (handle, view) = mount(cx, directory.path());
        cx.update_window(handle, |_, window, cx| {
            settle(&view, window, cx);
            let first = window.find(("open-recent", 0usize));
            assert_eq!(view.read(cx).projects[8].name, "Demo 9");
            assert_eq!(first.label(), Some("Open Demo 1"));
            assert!(first.visible());
            assert_eq!(
                first.bounds().size.width,
                window.find("Open folder").bounds().size.width
            );
            if expected == 1 {
                window.click(("open-recent", 0usize), cx);
            }
        })
        .unwrap();
        if expected == 9 {
            cx.simulate_keystrokes(handle, "ctrl-9");
        }
        cx.update_window(handle, |_, window, cx| {
            settle(&view, window, cx);
            let workspace = view.read(cx);
            assert_eq!(
                workspace.dashboard.as_ref().unwrap().project.name,
                format!("Demo {expected}")
            );
            assert!(!workspace.active() && !workspace.trusted);
            assert!(window.find("Add project").visible());
        })
        .unwrap();
        cx.simulate_keystrokes(handle, "ctrl-o");
        cx.update_window(handle, |_, _, cx| assert_eq!(view.read(cx).page, Page::Add))
            .unwrap();
    }
}

#[gpui_kit::test]
fn project_form_creates_edits_and_saves_without_raw_toml(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE);
    let (handle, view) = mount_at(cx, directory.path(), 1020., 680.);
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        window.click("New configuration", cx);
    })
    .unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![directory.path().into()]));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert!(window.find("Add Service").visible());
        let set =
            |field: crate::form::Field, value: &'static str, window: &mut Window, cx: &mut App| {
                field.update(cx, |state, cx| state.set_value(value, window, cx));
            };
        let name = view.read(cx).form.as_ref().unwrap().name.clone();
        set(name.clone(), "", window, cx);
        window.click("Save", cx);
        assert_eq!(
            view.read(cx).problem.as_deref(),
            Some("Project name is required.")
        );
        set(name, "My project", window, cx);
        window.click("Add Service", cx);
        assert!(window.find("Add argument").visible());
        window.click("Add to draft", cx);
        assert_eq!(
            view.read(cx).problem.as_deref(),
            Some("Service name is required.")
        );
        let fields = |cx: &App| {
            let input = view
                .read(cx)
                .form
                .as_ref()
                .unwrap()
                .service
                .as_ref()
                .unwrap();
            (input.name.clone(), input.id.clone(), input.program.clone())
        };
        let (name, id, program) = fields(cx);
        set(name, "API", window, cx);
        set(id, "api", window, cx);
        window.click("Add to draft", cx);
        assert_eq!(
            view.read(cx).problem.as_deref(),
            Some("Program is required.")
        );
        set(program, "unused", window, cx);
        window.click("Add argument", cx);
        let arg = view
            .read(cx)
            .form
            .as_ref()
            .unwrap()
            .service
            .as_ref()
            .unwrap()
            .args[0]
            .clone();
        set(arg, "path with spaces", window, cx);
        let cwd = view
            .read(cx)
            .form
            .as_ref()
            .unwrap()
            .service
            .as_ref()
            .unwrap()
            .directory
            .clone();
        set(cwd.clone(), "missing-folder", window, cx);
        window.click("Add to draft", cx);
        settle(&view, window, cx);
        assert!(
            view.read(cx)
                .problem
                .as_ref()
                .unwrap()
                .contains("missing or inaccessible")
        );
        assert!(!path.exists());
        set(cwd, ".", window, cx);
        window.click("Add to draft", cx);
        settle(&view, window, cx);
        assert!(!path.exists());
        window.click("Add Service", cx);
        let (name, id, program) = fields(cx);
        set(name, "Web", window, cx);
        set(id.clone(), "api", window, cx);
        set(program, "unused", window, cx);
        window.click("Add to draft", cx);
        assert!(
            view.read(cx)
                .problem
                .as_ref()
                .unwrap()
                .contains("already in use")
        );
        set(id, "web", window, cx);
        window.click(("dependency", 0usize), cx);
        window.click("Add to draft", cx);
        settle(&view, window, cx);
        window.click(("edit-service", 0usize), cx);
        let (name, _, _) = fields(cx);
        set(name, "Updated API", window, cx);
        window.click("Apply changes", cx);
        settle(&view, window, cx);
        assert!(!path.exists());
        window.click("Save", cx);
        settle(&view, window, cx);
        let workspace = view.read(cx);
        assert_eq!(workspace.page, Page::Review(None));
        assert!(!workspace.active() && !workspace.trusted);
        let project = orchestrator_core::config::Project::load(&path).unwrap();
        assert_eq!(project.name, "My project");
        assert_eq!(project.services.len(), 2);
        assert_eq!(project.services[0].name, "Updated API");
        assert_eq!(project.services[0].args, ["path with spaces"]);
        assert_eq!(project.services[1].depends_on, ["api"]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn duplicate_service_is_editable_masked_and_only_written_on_save(cx: &mut TestAppContext) {
    use orchestrator_core::config::FormDocument;
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(FILE);
    let original = "version=1\nname='Demo'\n[[services]]\nid='db'\nname='Database'\nprogram='unused'\n\
        [[services]]\nid='api'\nname='API'\nprogram='unused'\nargs=['two words', '']\ncwd='.'\n\
        description='Backend'\nendpoint='http://localhost:8081'\ndepends_on=['db']\n\
        startup_timeout_ms=3000\nshutdown_timeout_ms=2000\n[services.env]\nTEST='private'\n";
    std::fs::write(&file, original).unwrap();
    let (handle, view) = mount_at(cx, directory.path(), 1020., 680.);
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        window.click("Configure", cx);
        settle(&view, window, cx);
        window.click(("duplicate-service", 1usize), cx);
        window.click("Cancel", cx);
        assert_eq!(
            view.read(cx).form.as_ref().unwrap().document.services.len(),
            2
        );
        window.click(("duplicate-service", 1usize), cx);
        let fields = view
            .read(cx)
            .form
            .as_ref()
            .unwrap()
            .service
            .as_ref()
            .unwrap();
        assert!(fields.env[0].1.read(cx).presentation().is_masked());
        assert_eq!(fields.id.read(cx).value().as_str(), "api-copy");
        fields
            .name
            .clone()
            .update(cx, |input, cx| input.set_value("Second API", window, cx));
        window.click("Add to draft", cx);
        settle(&view, window, cx);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        window.click("Save", cx);
        settle(&view, window, cx);
        let saved = FormDocument::read(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let mut source = FormDocument::read(original).unwrap().services;
        assert_eq!(saved.services[..2], source);
        let mut copy = source.pop().unwrap();
        copy.id = "api-copy".into();
        copy.name = "Second API".into();
        assert_eq!(saved.services[2], copy);
        assert!(!view.read(cx).trusted && !view.read(cx).active());
    })
    .unwrap();
}

#[gpui_kit::test]
fn dashboard_add_service_cancel_and_raw_editor_share_an_unsaved_draft(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(FILE);
    let original =
        "version=1\nname='Old'\n[[services]]\nid='app'\nname='App'\nprogram='unused' # keep\n";
    std::fs::write(&file, original).unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        window.click("Add Service", cx);
        settle(&view, window, cx);
        window.click("Add variable", cx);
        let fields = view
            .read(cx)
            .form
            .as_ref()
            .unwrap()
            .service
            .as_ref()
            .unwrap();
        assert!(fields.env[0].1.read(cx).presentation().is_masked());
        window.click("Cancel", cx);
        let form = view.read(cx).form.as_ref().unwrap();
        assert_eq!(form.document.services.len(), 1);
        form.name
            .clone()
            .update(cx, |input, cx| input.set_value("Draft", window, cx));
        window.click("Edit TOML", cx);
        let editor = view.read(cx).editor.clone();
        let text = editor.read(cx).value();
        assert!(text.contains("Draft") && text.contains("# keep"));
        editor.update(cx, |input, cx| {
            input.set_value(text.replace("Draft", "From TOML"), window, cx)
        });
        window.click("Use form", cx);
        assert_eq!(
            view.read(cx)
                .form
                .as_ref()
                .unwrap()
                .name
                .read(cx)
                .value()
                .as_str(),
            "From TOML"
        );
        window.click("Discard & close", cx);
        assert_eq!(std::fs::read_to_string(file).unwrap(), original);
    })
    .unwrap();
}

#[gpui_kit::test]
fn updates_are_manual_and_downloads_do_not_lock_navigation(cx: &mut TestAppContext) {
    use crate::updates::Updates;
    use std::sync::{Arc, atomic::AtomicU8};

    let directory = tempfile::tempdir().unwrap();
    let (handle, view) = mount_at(cx, directory.path(), 1020., 680.);
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        window.click("Settings", cx);
        window.click("App updates", cx);
        assert!(matches!(view.read(cx).updates, Updates::Idle));
        assert!(window.find("Check for updates").visible());
        assert!(window.find("releases").visible());
        assert!(window.try_find("Install update").is_none());
        view.update(cx, |view, cx| {
            view.updates = Updates::Downloading {
                progress: Arc::new(AtomicU8::new(42)),
                shown: 0,
            };
            view.handle(Intent::CheckUpdates, window, cx);
            view.handle(Intent::InstallUpdate, window, cx);
        });
        settle(&view, window, cx);
        assert!(matches!(
            view.read(cx).updates,
            Updates::Downloading { shown: 42, .. }
        ));
        assert!(window.try_find("Check for updates").is_none());
        window.click("Back", cx);
        assert_eq!(view.read(cx).page, Page::Home);
        view.update(cx, |view, cx| {
            view.updates = Updates::Failed("Connection failed.");
            view.handle(Intent::CheckUpdates, window, cx);
        });
        window.click("Settings", cx);
        assert!(matches!(view.read(cx).updates, Updates::Failed(_)));
        assert!(window.find("Check for updates").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn startup_choice_applies_on_next_launch_and_never_starts_services(cx: &mut TestAppContext) {
    use orchestrator_app::projects::StartupPage;
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join(FILE);
    std::fs::write(
        &config,
        "version=1\nname='Demo'\n[[services]]\nid='app'\nname='App'\nprogram='unused'",
    )
    .unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert_eq!(view.read(cx).startup_page, StartupPage::Welcome);
        window.click("Settings", cx);
        window.click("Startup page", cx);
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "down down enter");
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert_eq!(view.read(cx).page, Page::Settings);
        assert_eq!(view.read(cx).startup_page, StartupPage::LastProject);
        window.click("Back", cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        assert!(view.read(cx).dashboard.is_some());
    })
    .unwrap();

    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert_eq!(
            view.read(cx).dashboard.as_ref().unwrap().project.name,
            "Demo"
        );
        assert_eq!(view.read(cx).states[0].status, Status::Stopped);
        assert!(window.find("Start all").visible());
        window.click("Settings", cx);
        window.click("Startup page", cx);
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "down enter");
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert!(view.read(cx).dashboard.is_some());
    })
    .unwrap();

    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert_eq!(view.read(cx).startup_page, StartupPage::Welcome);
        assert!(view.read(cx).dashboard.is_none());
        assert_eq!(view.read(cx).projects.len(), 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn settings_fills_the_content_pane_without_covering_navigation(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join(FILE),
        "version=1\nname='Demo'\n[[services]]\nid='app'\nname='App'\nprogram='unused'",
    )
    .unwrap();
    let (handle, view) = mount_at(cx, directory.path(), 1600., 900.);
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        window.click("Settings", cx);
        let welcome_back = window.find("Back").bounds();
        let general = window.find("General").bounds();
        assert!(general.left() < px(40.) && welcome_back.top() < px(40.));
        assert!(welcome_back.right() > px(1100.) && welcome_back.right() < px(1400.));
        window.click("Back", cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        let sidebar = window.find("Settings").bounds();
        window.click("Settings", cx);
        assert_eq!(window.find("Settings").bounds(), sidebar);
        assert!(window.find("Add project").visible());
        let back = window.find("Back").bounds();
        let navigation = window.find("Services").bounds();
        assert!(navigation.left() > sidebar.right());
        assert!(window.find("Startup page").bounds().left() > navigation.right());
        assert!(back.right() > welcome_back.right());
        window.click("Services", cx);
        let density = window.find("Compact rows").bounds();
        assert_eq!(density.right(), back.right());
        assert!(back.top() < px(40.) && density.top() < px(180.));
        assert!(density.left() > sidebar.right());
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "escape");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(view.read(cx).page, Page::Home);
        assert!(window.find("Start all").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn settings_search_filters_across_sections_and_clears_before_leaving(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (handle, view) = mount_at(cx, directory.path(), 1020., 680.);
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        window.click("Settings", cx);
        assert!(window.find("Startup page").visible());
        assert!(window.try_find("Resource monitor").is_none());
        assert!(window.find("Background failure notifications").visible());
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "ctrl-f c p u");
    cx.update_window(handle, |_, window, cx| {
        let search = view.read(cx).settings_search.clone();
        assert!(search.read(cx).focus_handle(cx).is_focused(window));
        assert_eq!(search.read(cx).value(), "cpu");
        assert!(window.find("Resource monitor").visible());
        assert!(window.try_find("Startup page").is_none());
        assert!(window.try_find("Compact rows").is_none());
        assert!(view.read(cx).search.read(cx).value().is_empty());
        search.update(cx, |input, cx| {
            input.set_value("nothing-matches", window, cx)
        });
        window.draw(cx).clear(cx);
        assert!(window.find("Clear search").visible());
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "escape");
    cx.update_window(handle, |_, window, cx| {
        assert!(window.find("Startup page").visible());
        assert_eq!(view.read(cx).page, Page::Settings);
        let search = view.read(cx).settings_search.clone();
        assert!(search.read(cx).value().is_empty());
        search.update(cx, |input, cx| {
            input.set_value("  TRAY  close ", window, cx)
        });
        window.draw(cx).clear(cx);
        assert!(window.find("On close").visible());
        assert!(window.try_find("Startup page").is_none());
        window.click("Services", cx);
        assert!(search.read(cx).value().is_empty());
        assert!(window.find("Compact rows").visible());
        assert!(window.find("Resource monitor").visible());
        window.click("Keyboard shortcuts", cx);
        assert!(window.try_find("Resource monitor").is_none());
        assert!(window.find("Back").visible());
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "escape");
    assert_eq!(view.read_with(cx, |view, _| view.page.clone()), Page::Home);
}

#[gpui_kit::test]
fn dashboard_keeps_four_services_above_output_at_minimum_size(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut config = String::from("version=1\nname='Demo'\n");
    for index in 0..4 {
        config.push_str(&format!("[[services]]\nid='web-{index}'\nname='Service with a long display name {index}'\nprogram='unused'\ndescription='Long description'\nendpoint='localhost:310{index}'\n"));
        if index > 0 {
            config.push_str("depends_on=['web-0']\n");
        }
    }
    std::fs::write(directory.path().join(FILE), config).unwrap();
    let (handle, view) = mount_at(cx, directory.path(), 1020., 680.);
    let row_distance = |window: &mut Window| {
        let mut center = |index: usize| {
            window
                .within(("service", index))
                .find("Start")
                .bounds()
                .center()
                .y
        };
        center(1) - center(0)
    };
    let mut normal_height = px(0.);
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        let divider = window
            .find(("resizable-handle", 0usize))
            .bounds()
            .center()
            .y;
        normal_height = row_distance(window);
        let last = window.within(("service", 3usize)).find("Start").bounds();
        assert!(
            last.center().y + normal_height * 0.5 <= divider,
            "{last:?}, height {normal_height:?}, divider {divider:?}"
        );
        for id in ["open-address", "Copy address", "Start"] {
            let buttons = window.find_all(id);
            assert_eq!(buttons.len(), 4);
            for button in &buttons {
                assert!(button.visible());
                let bounds = button.bounds();
                assert!(bounds.origin.x + bounds.size.width <= px(1020.));
                assert_eq!(bounds.origin.x, buttons[0].bounds().origin.x);
            }
        }
        assert_eq!(window.find("Copy").disabled(), Some(true));
        assert!(window.find("Clear").visible());
        assert_eq!(window.find("services-filter").label(), Some("All services"));
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "ctrl-,");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(view.read(cx).page, Page::Settings);
        window.click("Services", cx);
        window.click("Compact rows", cx);
        window.click("Back", cx);
        assert!(row_distance(window) < normal_height);
        assert_eq!(window.find_all("Copy address").len(), 4);
    })
    .unwrap();
}

#[gpui_kit::test]
fn dashboard_resize_and_compact_actions(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join(FILE),
        "version=1\nname='Demo'\n[[services]]\nid='app'\nname='App'\nprogram='unused'",
    )
    .unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        let divider = |window: &Window| window.find(("resizable-handle", 0usize)).bounds().center();
        let initial = divider(window);
        let shift = gpui_kit::point(px(0.), px(96.));
        window.drag(initial, initial - shift, cx);
        assert!(divider(window).y < initial.y - px(70.));
        window.drag(divider(window), initial + shift, cx);
        assert!(divider(window).y > initial.y + px(70.));
        assert!(window.find("Pause").visible());
        for (id, label) in [
            ("Start", "Start App"),
            ("Configure", "Edit project configuration"),
            ("Reload", "Reload project"),
            ("Pause", "Pause log display"),
            ("Copy", "Copy filtered logs"),
        ] {
            let button = window.find(id);
            assert!(button.visible(), "{id}");
            assert_eq!(button.label(), Some(label));
            assert!(button.bounds().size.width < window.find("Start all").bounds().size.width);
        }
        for hidden in ["Stop", "Restart", "Logs"] {
            assert!(window.try_find(hidden).is_none(), "{hidden}");
        }
        window.click("Pause", cx);
        assert_eq!(window.find("Resume").label(), Some("Resume log display"));
        window.click("Resume", cx);
        assert!(!view.read(cx).console.paused);
        assert!(window.find_all("Config").is_empty());
        window.click("Configure", cx);
        settle(&view, window, cx);
        assert_eq!(view.read(cx).page, Page::Editor);
    })
    .unwrap();
}

#[gpui_kit::test]
fn configured_addresses_are_available_without_starting(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join(FILE), "version=1\nname='Demo'\n[[services]]\nid='web'\nname='Web'\nprogram='unused'\nendpoint='localhost:3100'\n[[services]]\nid='redis'\nname='Redis'\nprogram='unused'\nendpoint='tcp://127.0.0.1:6379'").unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        assert!(!view.read(cx).active());
        assert_eq!(window.find_all("open-address").len(), 1);
        assert_eq!(window.find_all("Copy address").len(), 2);
        window.click("open-address", cx);
        window.within(("service", 1usize)).click("Copy address", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("127.0.0.1:6379")
        );
    })
    .unwrap();
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:3100"));
}

#[gpui_kit::test]
fn review_preserves_only_the_selected_launch_and_its_dependencies(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let helper = std::env::current_exe().unwrap();
    let mut config = String::from("version=1\nname='Demo'\n");
    for (id, dependencies) in [("db", "[]"), ("web", "['db']"), ("other", "[]")] {
        config.push_str(&format!(
            "[[services]]\nid='{id}'\nname='{id}'\nprogram='{}'\nargs=['--exact','tests::helper','--nocapture']\ndepends_on={dependencies}\n[services.env]\nORCHESTRATOR_UI_TEST='yes'\n",
            helper.display()
        ));
    }
    std::fs::write(directory.path().join(FILE), config).unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        window.click("Start all", cx);
        window.click("Back", cx);
        assert!(!view.read(cx).trusted && !view.read(cx).active());
        window.within(("service", 1usize)).click("Start", cx);
        assert!(window.try_find("Trust & start all").is_none());
        window.click("Trust & start service", cx);
        settle(&view, window, cx);
        let workspace = view.read(cx);
        assert_eq!(workspace.page, Page::Home);
        assert_eq!(workspace.states[0].status, Status::Running);
        assert_eq!(workspace.states[1].status, Status::Running);
        assert_eq!(workspace.states[2].status, Status::Stopped);
        window.within(("service", 2usize)).click("Start", cx);
        settle(&view, window, cx);
        assert_eq!(view.read(cx).states[2].status, Status::Running);
        window.click("Stop all", cx);
        window.click("confirm-stop-all", cx);
        assert_eq!(
            view.read(cx).stop_progress().as_deref(),
            Some("Stopping services · 3 of 3 remaining")
        );
        assert!(window.find_all("Stop").is_empty());
        assert!(window.find_all("Restart").is_empty());
        settle(&view, window, cx);
        assert!(!view.read(cx).active());
        assert!(view.read(cx).stop_progress().is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn review_rejects_edits_before_approval_without_replaying_start(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(FILE);
    let config = "version=1\nname='Demo'\n[[services]]\nid='app'\nname='App'\nprogram='unused'";
    std::fs::write(&file, config).unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        window.click("Start all", cx);
        std::fs::write(&file, format!("{config}\nargs=['changed']")).unwrap();
        window.click("Trust & start all", cx);
        settle(&view, window, cx);
        assert!(
            view.read(cx)
                .problem
                .as_ref()
                .unwrap()
                .contains("Configuration changed")
        );
        assert!(!view.read(cx).trusted);
        window.click("Back", cx);
        window.click("Reload", cx);
        settle(&view, window, cx);
        window.click("Review & trust", cx);
        window.click("Trust only", cx);
        settle(&view, window, cx);
        assert!(view.read(cx).trusted);
        assert_eq!(view.read(cx).states[0].status, Status::Stopped);
    })
    .unwrap();
}

fn assert_modal_centered(window: &Window) {
    let center = window.find("modal-panel").bounds().center();
    let viewport = window.viewport_size();
    assert!((center.x - viewport.width / 2.).abs() <= px(0.5));
    assert!((center.y - viewport.height / 2.).abs() <= px(0.5));
}

#[gpui_kit::test]
fn exit_confirmation_keeps_services_and_output_visible(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let helper = std::env::current_exe().unwrap();
    std::fs::write(directory.path().join(FILE), format!(
        "version=1\nname='Demo'\n[[services]]\nid='app'\nname='Test service'\nprogram='{}'\nargs=['--exact','tests::helper','--nocapture']\n[services.env]\nORCHESTRATOR_UI_TEST='yes'",
        helper.display()
    )).unwrap();
    let (handle, view) = mount_at(cx, directory.path(), 1020., 680.);
    let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
    let service = visual.update(|window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        window.click("Start all", cx);
        window.click("Trust & start all", cx);
        settle(&view, window, cx);
        window.find("Stop").bounds()
    });
    assert!(!visual.simulate_close());
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(view.read(cx).page, Page::Exit);
        assert!(window.find("Stop and exit").visible());
        assert_modal_centered(window);
        assert_eq!(window.find("Stop").bounds(), service);
        assert!(window.find("Pause").visible());
        window.click("Stop", cx);
        window.click("Pause", cx);
        assert!(view.read(cx).pending.is_none());
        assert!(!view.read(cx).console.paused);
    });
    cx.simulate_keystrokes(handle, "tab tab tab");
    visual.update(|window, cx| {
        assert!(
            view.read(cx)
                .confirmation_focus
                .contains_focused(window, cx)
        );
    });
    cx.simulate_keystrokes(handle, "escape");
    visual.update(|_, cx| {
        assert_eq!(view.read(cx).page, Page::Home);
        assert!(view.read(cx).active());
    });
    assert!(!visual.simulate_close());
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("Stop and exit", cx);
        assert_eq!(view.read(cx).pending, Some("Closing"));
        assert!(window.try_find("Stop and exit").is_none());
        assert!(window.find("Pause").visible());
        assert_eq!(
            view.read(cx).stop_progress().as_deref(),
            Some("Closing · 1 of 1 remaining")
        );
    });
    for _ in 0..500 {
        visual.update(|window, cx| view.update(cx, |view, cx| view.poll(window, cx)));
        if !cx.windows().contains(&handle) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("Window stayed open after Stop and exit");
}

#[gpui_kit::test]
fn dashboard_trust_control_and_logs(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (handle, view) = mount(cx, directory.path());
    let helper = std::env::current_exe().unwrap();
    std::fs::write(directory.path().join(FILE),format!("version=1\nname='UI test'\n[[services]]\nid='app'\nname='Test service'\nprogram='{}'\nargs=['--exact','tests::helper','--nocapture']\n[services.env]\nORCHESTRATOR_UI_TEST='yes'",helper.display())).unwrap();
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        window.click("Start all", cx);
        assert!(matches!(view.read(cx).page, Page::Review(Some(_))));
        window.click("Trust & start all", cx);
        settle(&view, window, cx);
        assert!(view.read(cx).trusted);
        assert_eq!(view.read(cx).page, Page::Home);
        assert_eq!(view.read(cx).states[0].status, Status::Running);
        assert!(window.try_find("Start").is_none());
        for (id, label) in [
            ("Stop", "Stop Test service"),
            ("Restart", "Restart Test service"),
            ("Logs", "Show logs for Test service"),
        ] {
            let button = window.find(id);
            assert!(button.visible());
            assert_eq!(button.label(), Some(label));
        }
        window.click("Logs", cx);
        assert_eq!(view.read(cx).console.service.as_deref(), Some("app"));
        for _ in 0..100 {
            if !view.read(cx).console.visible("CONNECTED").is_empty()
                && !view.read(cx).console.visible("Listening").is_empty()
                && view.read(cx).states[0].endpoint.is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            view.update(cx, |view, cx| view.poll(window, cx));
        }
        window.draw(cx).clear(cx);
        assert!(
            view.read(cx)
                .console
                .copy("")
                .contains("Stderr sshcon: CONNECTED")
        );
        assert!(view.read(cx).console.copy("").contains("Stdout Listening"));
        window.click("Copy", cx);
        assert!(
            cx.read_from_clipboard()
                .unwrap()
                .text()
                .unwrap()
                .contains("Stdout Listening")
        );
        window.click("Clear", cx);
        assert_eq!(window.find("Copy").disabled(), Some(true));
        window.click("Copy address", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("127.0.0.1:7210")
        );
        window.click("open-address", cx);
        window.click("Pause", cx);
        window.click("Restart", cx);
        settle(&view, window, cx);
        assert!(view.read(cx).active());
        for _ in 0..100 {
            if view.read(cx).states[0].endpoint.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            view.update(cx, |view, cx| view.poll(window, cx));
        }
        window.draw(cx).clear(cx);
        assert!(view.read(cx).console.paused);
        assert!(window.find("open-address").visible());
        let service = window.find("Stop").bounds();
        window.click("Stop all", cx);
        assert_eq!(view.read(cx).page, Page::Stop);
        assert!(window.find("confirm-stop-all").visible());
        assert_modal_centered(window);
        assert_eq!(window.find("Stop").bounds(), service);
        window.click("Resume", cx);
        assert!(view.read(cx).console.paused);
        window.click("Back", cx);
        assert!(view.read(cx).pending.is_none());
        assert!(view.read(cx).active());
        window.click("Stop all", cx);
        window.click("confirm-stop-all", cx);
        assert_eq!(view.read(cx).page, Page::Home);
        assert_eq!(view.read(cx).pending, Some("Stopping all services"));
        assert!(window.try_find("Back").is_none());
        assert_eq!(window.find("Stop all").disabled(), Some(true));
        assert_eq!(window.find("Start all").disabled(), Some(true));
        window.click("Resume", cx);
        assert!(!view.read(cx).console.paused);
        settle(&view, window, cx);
        assert_eq!(view.read(cx).page, Page::Home);
        assert_eq!(view.read(cx).states[0].status, Status::Stopped);
        assert!(window.find("Start").visible());
        for hidden in ["Stop", "Restart", "Logs"] {
            assert!(window.try_find(hidden).is_none(), "{hidden}");
        }
        assert!(window.try_find("open-address").is_none());
        window.click("Reload", cx);
        settle(&view, window, cx);
        assert!(view.read(cx).trusted && !view.read(cx).active());
        assert!(window.find("Inspect commands").visible());
        let path = directory.path().join(FILE);
        std::fs::write(
            &path,
            std::fs::read_to_string(&path)
                .unwrap()
                .replace("'yes'", "'exit'"),
        )
        .unwrap();
        window.click("Reload", cx);
        settle(&view, window, cx);
        assert!(!view.read(cx).trusted);
        assert!(view.read(cx).console.visible("").is_empty());
        window.click("Start", cx);
        window.click("Trust & start service", cx);
        settle(&view, window, cx);
        for _ in 0..150 {
            if !view.read(cx).active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            view.update(cx, |view, cx| view.poll(window, cx));
        }
        window.draw(cx).clear(cx);
        assert_eq!(view.read(cx).states[0].status, Status::Failed);
        assert_eq!(view.read(cx).states[0].exit_code, Some(27));
        assert!(window.find("Start").visible());
        for hidden in ["Stop", "Restart", "Logs"] {
            assert!(window.try_find(hidden).is_none(), "{hidden}");
        }
        assert!(
            view.read(cx)
                .problem
                .as_ref()
                .unwrap()
                .starts_with("Service 'app': Stopped unexpectedly.")
        );
    })
    .unwrap();
    assert_eq!(cx.opened_url().as_deref(), Some("https://127.0.0.1:7210"));
}

#[gpui_kit::test]
fn palette_filters_actions_and_preferences_persist(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| settle(&view, window, cx))
        .unwrap();
    cx.simulate_keystrokes(handle, "ctrl-shift-p");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(view.read(cx).page, Page::Palette);
        view.read(cx)
            .palette
            .clone()
            .update(cx, |input, cx| input.set_value("settings", window, cx));
        assert_eq!(view.read(cx).commands(cx).len(), 1);
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "enter");
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(view.read(cx).page, Page::Settings);
        window.click("Services", cx);
        window.click("Resource monitor", cx);
        settle(&view, window, cx);
        assert!(view.read(cx).preferences.resources);
        window.click("General", cx);
        window.click("On close", cx);
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "down down down enter");
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        assert_eq!(
            view.read(cx).preferences.close,
            orchestrator_app::projects::CloseMode::Exit
        );
    })
    .unwrap();
    let client = Client::connect(directory.path().join("catalog"));
    assert!(
        matches!(client.replies.recv_timeout(Duration::from_secs(2)).unwrap(),Ok(orchestrator_app::Response::Loaded{preferences,..}) if preferences.resources && preferences.close==orchestrator_app::projects::CloseMode::Exit)
    );
}

#[gpui_kit::test]
fn detects_and_reviews_templates_without_launching(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("go.mod"), []).unwrap();
    std::fs::write(
        directory.path().join(FILE),
        "version=1\nname='Demo'\n[[services]]\nid='go'\nname='Original'\nprogram='unused'",
    )
    .unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        window.click("Configure", cx);
        settle(&view, window, cx);
        window.click("Detect services", cx);
        settle(&view, window, cx);
        assert_eq!(view.read(cx).suggestions.len(), 1);
        window.click(("preset", 0usize), cx);
        let fields = view
            .read(cx)
            .form
            .as_ref()
            .unwrap()
            .service
            .as_ref()
            .unwrap();
        assert_eq!(fields.id.read(cx).value().as_ref(), "go-2");
        window.click("Cancel", cx);
        window.click("Templates", cx);
        assert!(view.read(cx).suggestions.len() > 4);
        assert!(!view.read(cx).active());
        assert_eq!(
            orchestrator_core::config::Project::load(directory.path())
                .unwrap()
                .services
                .len(),
            1
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn profile_port_review_and_error_navigation(cx: &mut TestAppContext) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let directory = tempfile::tempdir().unwrap();
    let config = format!(
        "version=1\nname='Demo'\n[[services]]\nid='api'\nname='API'\nprofiles=['Backend']\nprogram='missing-demo-8721.exe'\nendpoint='{}'",
        listener.local_addr().unwrap()
    );
    std::fs::write(directory.path().join(FILE), config).unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        assert!(window.find("run-profile").visible());
        view.update(cx, |view, cx| {
            view.handle(Intent::Profile(Some("Backend".into())), window, cx)
        });
        window.draw(cx).clear(cx);
        window.click("start-profile", cx);
        window.click("Trust & start profile", cx);
        settle(&view, window, cx);
        assert!(matches!(view.read(cx).page, Page::Conflict(..)));
        assert!(!view.read(cx).active());
        window.click("Start anyway", cx);
        settle(&view, window, cx);
        assert_eq!(view.read(cx).states[0].status, Status::Failed);
        window.click("Errors (1)", cx);
        window.click("Show logs · api", cx);
        assert_eq!(view.read(cx).console.service.as_deref(), Some("api"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn quick_task_only_projects_require_an_individual_launch(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join(FILE),format!("version=1\nname='Demo'\n[[services]]\nid='task'\nname='Build'\nprogram='{}'\nargs=['--exact','tests::helper']\ntask=true",std::env::current_exe().unwrap().display())).unwrap();
    let (handle, view) = mount(cx, directory.path());
    cx.update_window(handle, |_, window, cx| {
        settle(&view, window, cx);
        view.update(cx, |view, cx| {
            view.handle(Intent::Open(directory.path().into()), window, cx)
        });
        settle(&view, window, cx);
        assert_eq!(window.find("Start all").disabled(), Some(true));
        window.click("Review & trust", cx);
        assert!(window.try_find("Trust & start all").is_none());
        window.click("Back", cx);
        window.within(("service", 0usize)).click("Start", cx);
        window.click("Trust & run task", cx);
        settle(&view, window, cx);
        for _ in 0..100 {
            if view.read(cx).states[0].status == Status::Exited {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            view.update(cx, |view, cx| view.poll(window, cx));
        }
        assert_eq!(view.read(cx).states[0].exit_code, Some(0));
        assert!(!view.read(cx).active());
    })
    .unwrap();
}
