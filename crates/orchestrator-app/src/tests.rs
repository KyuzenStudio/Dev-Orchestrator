use super::*;
use orchestrator_core::{Action, Status, config::FILE};
use projects::StartupPage;
use std::{fs, path::Path, time::Duration};

const WAIT: Duration = Duration::from_secs(10);

fn reply(client: &Client) -> Response {
    client.replies.recv_timeout(WAIT).unwrap().unwrap()
}

fn configure(root: &Path, name: &str) {
    let helper = std::env::current_exe().unwrap();
    fs::write(root.join(FILE),format!("version=1\nname='{name}'\n[[services]]\nid='app'\nname='App'\nprogram='{}'\nargs=['--exact','orchestration::tests::fixture','--nocapture']\n[services.env]\nORCHESTRATOR_TEST_MODE='eof'",helper.display())).unwrap();
}

#[test]
fn project_order_and_pins_survive_registration_trust_and_restart() {
    use projects::ProjectChange::{MoveTo, Pin};
    let catalog = tempfile::tempdir().unwrap();
    let client = Client::connect(catalog.path().into());
    reply(&client);
    let open = |name: &str| {
        let folder = catalog.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        configure(&folder, name);
        client.submit(Request::Open(folder)).unwrap();
        let Response::Opened(board, entries) = reply(&client) else {
            panic!()
        };
        (board, entries)
    };
    let arrange = |entry: &Dashboard, change| {
        client
            .submit(Request::Arrange(entry.project.root.clone(), change))
            .unwrap();
        let Response::Projects(entries) = reply(&client) else {
            panic!()
        };
        entries
    };
    let names = |entries: &[projects::Entry]| {
        entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>()
    };
    let (first, _) = open("First");
    let (second, _) = open("Second");
    let (third, entries) = open("Third");
    assert_eq!(names(&entries), ["Third", "Second", "First"]);
    assert_eq!(open("First").1, entries);
    let moved = arrange(&first, MoveTo(third.project.root.clone()));
    assert_eq!(names(&moved), ["First", "Third", "Second"]);
    arrange(&second, Pin(true));
    arrange(&first, Pin(true));
    let pinned = arrange(&first, MoveTo(second.project.root.clone()));
    assert_eq!(names(&pinned), ["First", "Second", "Third"]);
    assert!(pinned[0].pinned && pinned[1].pinned && !pinned[2].pinned);
    client
        .submit(Request::Arrange(
            third.project.root.clone(),
            MoveTo(first.project.root.clone()),
        ))
        .unwrap();
    assert!(client.replies.recv_timeout(WAIT).unwrap().is_err());
    assert_eq!(
        names(&open("Newest").1),
        ["First", "Second", "Newest", "Third"]
    );
    let (board, _) = open("Second");
    client
        .submit(Request::Control(board.session, Action::Trust, None))
        .unwrap();
    assert!(matches!(
        reply(&client),
        Response::Controlled(Action::Trust)
    ));
    let entries = arrange(&first, Pin(false));
    assert_eq!(names(&entries), ["Second", "First", "Newest", "Third"]);
    assert!(entries[0].trusted() && entries[0].pinned && !entries[1].pinned);
    client.submit(Request::Shutdown).unwrap();
    assert!(matches!(reply(&client), Response::Closed));
    let restored = Client::connect(catalog.path().into());
    assert!(
        matches!(reply(&restored), Response::Loaded {projects, startup_page: StartupPage::Welcome, restored: Ok(None), ..} if projects == entries)
    );
}

#[test]
fn startup_tracks_the_last_opened_project_not_the_top_pin() {
    let catalog = tempfile::tempdir().unwrap();
    let connect = || Client::connect(catalog.path().into());
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    configure(first.path(), "First");
    configure(second.path(), "Second");
    let client = connect();
    reply(&client);
    for folder in [first.path(), second.path(), first.path()] {
        client.submit(Request::Open(folder.into())).unwrap();
        assert!(matches!(reply(&client), Response::Opened(..)));
    }
    client
        .submit(Request::Arrange(
            dunce::canonicalize(second.path()).unwrap(),
            projects::ProjectChange::Pin(true),
        ))
        .unwrap();
    reply(&client);
    client
        .submit(Request::SetStartupPage(StartupPage::LastProject))
        .unwrap();
    assert!(matches!(
        reply(&client),
        Response::StartupPageSaved(StartupPage::LastProject)
    ));
    let next = connect();
    let Response::Loaded {
        projects,
        startup_page: StartupPage::LastProject,
        restored: Ok(Some(board)),
        ..
    } = reply(&next)
    else {
        panic!()
    };
    assert!(projects[0].pinned);
    assert_eq!(projects[0].name, "Second");
    assert_eq!(board.project.name, "First");
    assert!(!board.project.trusted());
    assert!(next.changes.try_recv().is_err());
    fs::write(first.path().join(FILE), "invalid").unwrap();
    assert!(
        matches!(reply(&connect()), Response::Loaded {projects, restored: Err(_), ..} if projects.len() == 2)
    );
    fs::remove_file(first.path().join(FILE)).unwrap();
    assert!(matches!(
        reply(&connect()),
        Response::Loaded {
            restored: Err(_),
            ..
        }
    ));
    next.submit(Request::Remove(board.project.root)).unwrap();
    assert!(matches!(reply(&next), Response::Removed(_, true)));
    assert!(
        matches!(reply(&connect()), Response::Loaded {projects, restored: Ok(None), ..} if projects.len() == 1)
    );
}

#[test]
fn legacy_registry_defaults_to_welcome_and_failed_setting_writes_are_not_applied() {
    let catalog = tempfile::tempdir().unwrap();
    let file = catalog.path().join("projects.toml");
    fs::write(&file, "projects = []").unwrap();
    let mut registry = projects::Registry::load(catalog.path().into()).unwrap();
    assert_eq!(registry.startup_page, StartupPage::Welcome);
    fs::write(&file, "projects = [] # external change").unwrap();
    assert!(registry.set_startup_page(StartupPage::LastProject).is_err());
    assert_eq!(registry.startup_page, StartupPage::Welcome);
}

#[test]
fn registration_navigation_and_changed_config() {
    let catalog = tempfile::tempdir().unwrap();
    let first = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    configure(first.path(), "First");
    configure(other.path(), "Other");
    let client = Client::connect(catalog.path().into());
    assert!(matches!(reply(&client),Response::Loaded {projects, ..} if projects.is_empty()));
    for folder in [first.path(), other.path()] {
        client.submit(Request::Open(folder.into())).unwrap();
        let Response::Opened(board, _) = reply(&client) else {
            panic!()
        };
        assert_eq!(board.project.root, dunce::canonicalize(folder).unwrap());
        configure(folder, "Changed");
        client
            .submit(Request::Control(board.session, Action::Trust, None))
            .unwrap();
        assert!(client.replies.recv_timeout(WAIT).unwrap().is_err());
    }
    client.submit(Request::Shutdown).unwrap();
    assert!(matches!(reply(&client), Response::Closed));
    let client = Client::connect(catalog.path().into());
    let Response::Loaded {
        projects: entries, ..
    } = reply(&client)
    else {
        panic!()
    };
    assert_eq!(entries.len(), 2);
    client
        .submit(Request::Remove(entries[0].root.clone()))
        .unwrap();
    assert!(matches!(reply(&client),Response::Removed(entries,false) if entries.len()==1));
    assert!(other.path().join(FILE).is_file());
}

#[test]
fn trust_survives_reopen_but_is_scoped_to_the_reviewed_project() {
    let catalog = tempfile::tempdir().unwrap();
    let first = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    configure(first.path(), "Demo");
    configure(other.path(), "Demo");
    let open = |client: &Client, path: &Path| {
        client.submit(Request::Open(path.into())).unwrap();
        let Response::Opened(board, _) = reply(client) else {
            panic!()
        };
        board
    };
    let client = Client::connect(catalog.path().into());
    reply(&client);
    let board = open(&client, first.path());
    assert!(!board.project.trusted());
    client
        .submit(Request::Control(board.session, Action::Trust, None))
        .unwrap();
    assert!(matches!(
        reply(&client),
        Response::Controlled(Action::Trust)
    ));
    let recorded = fs::read_to_string(catalog.path().join("projects.toml")).unwrap();
    assert!(!recorded.contains("ORCHESTRATOR_TEST_MODE") && !recorded.contains("eof"));
    client.submit(Request::Shutdown).unwrap();
    assert!(matches!(reply(&client), Response::Closed));

    let client = Client::connect(catalog.path().into());
    reply(&client);
    let untrusted = open(&client, other.path());
    assert!(!untrusted.project.trusted());
    client
        .submit(Request::Control(board.session, Action::Trust, None))
        .unwrap();
    assert!(client.replies.recv_timeout(WAIT).unwrap().is_err());
    assert!(!open(&client, other.path()).project.trusted());
    let restored = open(&client, first.path());
    assert!(restored.project.trusted());
    assert!(client.changes.try_recv().is_err());
    for action in [Action::Start, Action::Stop] {
        client
            .submit(Request::Control(restored.session, action, None))
            .unwrap();
        assert!(matches!(reply(&client), Response::Controlled(_)));
    }
    client
        .submit(Request::Remove(restored.project.root))
        .unwrap();
    assert!(matches!(reply(&client), Response::Removed(_, true)));
    assert!(!open(&client, first.path()).project.trusted());
}

#[test]
fn stop_and_switch_validates_before_stopping_and_never_starts_the_destination() {
    let catalog = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let client = Client::connect(catalog.path().into());
    reply(&client);
    let open = |folder: &Path, name| {
        configure(folder, name);
        client.submit(Request::Open(folder.into())).unwrap();
        let Response::Opened(board, _) = reply(&client) else {
            panic!()
        };
        board
    };
    let other = open(destination.path(), "Destination");
    let board = open(source.path(), "Source");
    for action in [Action::Trust, Action::Start] {
        client
            .submit(Request::Control(board.session, action, None))
            .unwrap();
        assert!(matches!(reply(&client), Response::Controlled(_)));
    }
    for status in [Status::Starting, Status::Running] {
        assert_eq!(
            client.changes.recv_timeout(WAIT).unwrap().state.status,
            status
        );
    }
    let switch = |session| Request::StopAndSwitch {
        session,
        root: other.project.root.clone(),
    };
    let rejected = |request| {
        client.submit(request).unwrap();
        assert!(client.replies.recv_timeout(WAIT).unwrap().is_err());
        assert!(client.changes.try_recv().is_err());
    };
    rejected(Request::Open(other.project.root.clone()));
    rejected(switch(other.session));
    rejected(Request::StopAndSwitch {
        session: board.session,
        root: board.project.root.clone(),
    });
    fs::write(destination.path().join(FILE), "not valid TOML").unwrap();
    rejected(switch(board.session));
    fs::remove_file(destination.path().join(FILE)).unwrap();
    rejected(switch(board.session));

    configure(destination.path(), "Destination");
    client.submit(switch(board.session)).unwrap();
    let Response::Opened(opened, _) = reply(&client) else {
        panic!()
    };
    assert_eq!(opened.project, other.project);
    assert_ne!(opened.session, board.session);
    assert!(!opened.project.trusted());
    for status in [Status::Stopping, Status::Stopped] {
        let event = client.changes.recv_timeout(WAIT).unwrap();
        assert_eq!(event.session, board.session);
        assert_eq!(event.state.status, status);
    }
    rejected(Request::Control(board.session, Action::Start, None));
    rejected(Request::Control(opened.session, Action::Start, None));
    client.submit(Request::Shutdown).unwrap();
    assert!(matches!(reply(&client), Response::Closed));
}

#[test]
fn changing_the_destination_during_shutdown_keeps_the_stopped_source_selected() {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let release = source.path().join("release");
    configure(source.path(), "Source");
    configure(destination.path(), "Destination");
    let file = source.path().join(FILE);
    let text = fs::read_to_string(&file)
        .unwrap()
        .replace("'eof'", "'hold'");
    fs::write(
        file,
        format!("{text}\nORCHESTRATOR_RELEASE='{}'\n", release.display()),
    )
    .unwrap();
    let client = Client::connect(source.path().join("catalog"));
    reply(&client);
    let open = |folder: &Path| {
        client.submit(Request::Open(folder.into())).unwrap();
        let Response::Opened(board, _) = reply(&client) else {
            panic!()
        };
        board
    };
    let other = open(destination.path());
    let board = open(source.path());
    for action in [Action::Trust, Action::Start] {
        client
            .submit(Request::Control(board.session, action, None))
            .unwrap();
        reply(&client);
    }
    client
        .submit(Request::StopAndSwitch {
            session: board.session,
            root: other.project.root,
        })
        .unwrap();
    for status in [Status::Starting, Status::Running, Status::Stopping] {
        assert_eq!(
            client.changes.recv_timeout(WAIT).unwrap().state.status,
            status
        );
    }
    configure(destination.path(), "Changed");
    fs::write(release, []).unwrap();
    let Err(error) = client.replies.recv_timeout(WAIT).unwrap() else {
        panic!()
    };
    assert!(error.message.contains("destination changed"));
    assert_eq!(
        client.changes.recv_timeout(WAIT).unwrap().state.status,
        Status::Stopped
    );
    client.submit(Request::Edit).unwrap();
    assert!(
        matches!(reply(&client), Response::Editor(root, _, None) if root == board.project.root)
    );
}

#[test]
fn failed_trust_write_does_not_authorize_execution() {
    let catalog = tempfile::tempdir().unwrap();
    let directory = tempfile::tempdir().unwrap();
    configure(directory.path(), "Demo");
    let client = Client::connect(catalog.path().into());
    reply(&client);
    client
        .submit(Request::Open(directory.path().into()))
        .unwrap();
    let Response::Opened(board, _) = reply(&client) else {
        panic!()
    };
    fs::write(catalog.path().join("projects.toml"), "projects = []").unwrap();
    for action in [Action::Trust, Action::Start] {
        client
            .submit(Request::Control(board.session, action, None))
            .unwrap();
        assert!(client.replies.recv_timeout(WAIT).unwrap().is_err());
    }
    assert!(client.changes.try_recv().is_err());
}

#[test]
fn slow_log_consumer_does_not_lose_transitions() {
    let directory = tempfile::tempdir().unwrap();
    let client = Client::connect(directory.path().join("catalog"));
    reply(&client);
    configure(directory.path(), "Events");
    client
        .submit(Request::Open(directory.path().into()))
        .unwrap();
    let Response::Opened(board, _) = reply(&client) else {
        panic!()
    };
    let send = |action| {
        client
            .submit(Request::Control(board.session, action, None))
            .unwrap();
        assert!(matches!(reply(&client), Response::Controlled(_)));
    };
    send(Action::Trust);
    for _ in 0..3 {
        send(Action::Start);
        std::thread::sleep(Duration::from_millis(140));
        send(Action::Stop);
        for expected in [
            Status::Starting,
            Status::Running,
            Status::Stopping,
            Status::Stopped,
        ] {
            let event = client.changes.recv_timeout(WAIT).unwrap();
            assert_eq!(event.session, board.session);
            assert_eq!(event.state.status, expected);
        }
    }
    assert_eq!(client.output.try_iter().count(), 2);
    assert!(
        client
            .output
            .recv_timeout(WAIT)
            .unwrap()
            .lines
            .iter()
            .any(|line| line.text == "Stopped")
    );
    send(Action::Start);
    client.submit(Request::Shutdown).unwrap();
    assert!(matches!(reply(&client), Response::Closed));
    assert_eq!(
        client.changes.try_iter().last().unwrap().state.status,
        Status::Stopped
    );
}

fn request(client: &Client, request: Request) -> Response {
    client.submit(request).unwrap();
    reply(client)
}
fn opened(client: &Client, path: &Path) -> Dashboard {
    let Response::Opened(board, _) = request(client, Request::Open(path.into())) else {
        panic!()
    };
    board
}
fn start(client: &Client, session: u64) {
    for action in [Action::Trust, Action::Start] {
        assert!(matches!(
            request(client, Request::Control(session, action, None)),
            Response::Controlled(_)
        ));
    }
}
#[test]
fn projects_keep_distinct_jobs_and_trust_and_shutdown_together() {
    let workspace = tempfile::tempdir().unwrap();
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    configure(first.path(), "First");
    configure(second.path(), "Second");
    let client = Client::connect(workspace.path().into());
    reply(&client);
    let other = opened(&client, second.path());
    let board = opened(&client, first.path());
    let run = |session| {
        start(&client, session);
        loop {
            let event = client.changes.recv_timeout(WAIT).unwrap();
            if event.session == session && event.state.status == Status::Running {
                break event.state.pid.unwrap();
            }
        }
    };
    let pid = run(board.session);
    let Response::Opened(next, _) = request(
        &client,
        Request::KeepAndSwitch {
            session: board.session,
            root: other.project.root,
        },
    ) else {
        panic!()
    };
    assert!(!next.project.trusted());
    assert_eq!(next.background[0].states[0].pid, Some(pid));
    let other_pid = run(next.session);
    assert_ne!(pid, other_pid);
    fs::remove_file(first.path().join(FILE)).unwrap();
    client
        .submit(Request::Control(board.session, Action::Stop, None))
        .unwrap();
    assert!(client.replies.recv_timeout(WAIT).unwrap().is_err());
    let Response::Opened(back, _) = request(
        &client,
        Request::KeepAndSwitch {
            session: next.session,
            root: board.project.root,
        },
    ) else {
        panic!()
    };
    assert_eq!(back.session, board.session);
    assert_eq!(back.states[0].pid, Some(pid));
    client
        .submit(Request::Control(back.session, Action::Start, None))
        .unwrap();
    assert!(client.replies.recv_timeout(WAIT).unwrap().is_err());
    loop {
        let output = client.output.recv_timeout(WAIT).unwrap();
        if output.session == back.session && output.lines.iter().any(|line| line.text == "waiting")
        {
            break;
        }
    }
    assert_eq!(back.background[0].states[0].pid, Some(other_pid));
    assert!(matches!(
        request(&client, Request::Shutdown),
        Response::Closed
    ));
    let stopped: std::collections::HashSet<_> = client
        .changes
        .try_iter()
        .filter(|event| event.state.status == Status::Stopped)
        .map(|event| event.session)
        .collect();
    assert_eq!(
        stopped,
        std::collections::HashSet::from([next.session, board.session])
    );
}

#[test]
fn conflict_requires_override_and_does_not_close_listener() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let root = tempfile::tempdir().unwrap();
    configure(root.path(), "Conflict");
    let path = root.path().join(FILE);
    let text = fs::read_to_string(&path).unwrap().replace(
        "[services.env]",
        &format!(
            "endpoint='{}'\n[services.env]",
            listener.local_addr().unwrap()
        ),
    );
    fs::write(path, text).unwrap();
    let client = Client::connect(root.path().join("catalog"));
    reply(&client);
    let board = opened(&client, root.path());
    request(
        &client,
        Request::Control(board.session, Action::Trust, None),
    );
    assert!(
        matches!(request(&client,Request::Control(board.session,Action::Start,None)),Response::Conflict(_,_,text) if text.contains(&std::process::id().to_string()))
    );
    assert!(client.changes.try_recv().is_err());
    request(
        &client,
        Request::StartAnyway(board.session, Action::Start, None),
    );
    assert!(
        client
            .changes
            .try_iter()
            .any(|event| event.state.pid.is_some())
    );
    request(&client, Request::Shutdown);
    assert!(std::net::TcpStream::connect(listener.local_addr().unwrap()).is_ok());
}

#[test]
fn recovery_stops_after_limit_manual_stop_or_changed_file() {
    for mode in ["limit", "stop", "change"] {
        let root = tempfile::tempdir().unwrap();
        configure(root.path(), "Recovery");
        let path = root.path().join(FILE);
        let text = fs::read_to_string(&path)
            .unwrap()
            .replace("[services.env]", "restart_limit=1\n[services.env]")
            .replace("'eof'", "'exit'");
        fs::write(&path, text).unwrap();
        let client = Client::connect(root.path().join("catalog"));
        reply(&client);
        let board = opened(&client, root.path());
        start(&client, board.session);
        loop {
            let event = client.changes.recv_timeout(WAIT).unwrap();
            if event.state.retry_at.is_some() {
                break;
            }
        }
        if mode == "stop" {
            request(&client, Request::Control(board.session, Action::Stop, None));
        }
        if mode == "change" {
            fs::write(&path, "changed").unwrap();
        }
        let mut starts = 0;
        loop {
            let event = client.changes.recv_timeout(WAIT).unwrap();
            if event.state.status == Status::Starting {
                starts += 1;
            }
            if matches!(event.state.status, Status::Stopped | Status::Failed) {
                assert_eq!(event.state.retry_at, None);
                assert_eq!(
                    event.state.status,
                    if mode == "stop" {
                        Status::Stopped
                    } else {
                        Status::Failed
                    }
                );
                break;
            }
        }
        assert_eq!(starts, usize::from(mode == "limit"));
        request(&client, Request::Shutdown);
    }
}
