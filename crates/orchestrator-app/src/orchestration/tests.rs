use super::*;
use std::collections::HashSet;
use std::io::Read;

fn helper_args() -> [&'static str; 3] {
    ["--exact", "orchestration::tests::fixture", "--nocapture"]
}

#[test]
fn fixture() {
    match std::env::var("ORCHESTRATOR_TEST_MODE").as_deref() {
        Ok("listener") => {
            eprintln!("Now listening on: http://localhost:7001");
            eprintln!("Now listening on: https://localhost:7002");
            std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
        }
        Ok("eof") => {
            println!("waiting");
            eprintln!("diagnostic");
            std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
        }
        Ok("hold") => {
            std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
            let release = std::env::var_os("ORCHESTRATOR_RELEASE").unwrap();
            while !std::path::Path::new(&release).exists() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        Ok("exit") => std::process::exit(17),
        _ => (),
    }
}

fn project() -> Project {
    let mut text = String::from("version = 1\nname = 'Fixture'\n");
    for (id, deps) in [("app", "['db']"), ("db", "[]"), ("other", "[]")] {
        text.push_str(&format!("[[services]]\nid = '{id}'\nname = '{id}'\nprogram = '{}'\nargs = {:?}\ndepends_on = {deps}\nshutdown_timeout_ms = 1000\n[services.env]\nORCHESTRATOR_TEST_MODE = 'eof'\n", std::env::current_exe().unwrap().display(), helper_args()));
    }
    Project::parse(std::env::current_dir().unwrap(), &text).unwrap()
}

#[test]
fn endpoints_are_redacted_before_discovery_and_scoped_to_one_run() {
    let mut project = project();
    let service = &mut project.services[1];
    service
        .env
        .insert("ORCHESTRATOR_TEST_MODE".into(), "listener".into());
    service.env.insert("SECRET_PORT".into(), "7001".into());
    let session = Session::new(project);
    session.start(1);
    for _ in 0..100 {
        if session.states()[1].endpoint.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let states = session.states();
    assert_eq!(
        states[1].endpoint.as_ref().unwrap().address(),
        "localhost:7002"
    );
    assert!(states[0].endpoint.is_none());
    session.stop(1);
    assert!(session.states()[1].endpoint.is_none());
}

#[test]
fn manual_trust_start_restart_stop_and_switch() {
    let engine = Engine::default();
    engine.open(project()).unwrap();
    let session = engine.current().unwrap();
    let control = |action, target| engine.control(session.id, action, target);
    assert!(!engine.active());
    assert_eq!(
        control(Action::Start, None).unwrap_err().code,
        "ProjectNotTrusted"
    );
    control(Action::Trust, None).unwrap();
    assert!(!engine.active());
    assert!(control(Action::Start, Some("absent")).is_err());
    control(Action::Start, Some("app")).unwrap();
    let before = session.states();
    assert_eq!(before[0].status, Status::Running);
    assert_eq!(before[1].status, Status::Running);
    assert_eq!(before[2].status, Status::Stopped);
    assert!(engine.open(project()).is_err());
    assert!(control(Action::Stop, Some("db")).is_err());
    control(Action::Start, None).unwrap();
    let after = session.states();
    assert_eq!(before[0].pid, after[0].pid);
    assert!(after.iter().all(|state| state.status == Status::Running));
    control(Action::Restart, Some("app")).unwrap();
    assert_eq!(session.states()[1].pid, before[1].pid);
    control(Action::Stop, None).unwrap();
    assert!(
        session
            .states()
            .iter()
            .all(|state| state.status == Status::Stopped)
    );
    let (_, _, lines) = session.logs.since(0);
    let order: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("Starting") || line.text.starts_with("Stopping"))
        .map(|line| line.service.as_str())
        .collect();
    assert_eq!(order[..5], ["db", "app", "other", "app", "app"]);
    assert_eq!(order[5..].len(), 3);
    assert!(
        order[5..].iter().position(|&id| id == "app").unwrap()
            < order[5..].iter().position(|&id| id == "db").unwrap()
    );
    engine.open(project()).unwrap();
    assert!(control(Action::Start, None).is_err());
    assert!(!engine.current().unwrap().trusted.load(SeqCst));
}

#[test]
fn stop_all_releases_each_branch_after_its_own_dependents() {
    let folder = tempfile::tempdir().unwrap();
    let release = folder.path().join("release");
    let mut config = String::from("version=1\nname='Shutdown test'\n");
    for (id, deps, mode) in [
        ("api", "[]", "eof"),
        ("web", "['api']", "hold"),
        ("tunnel", "['api']", "eof"),
        ("redis", "[]", "eof"),
        ("db", "[]", "eof"),
        ("worker", "['db']", "eof"),
    ] {
        config.push_str(&format!(
            "[[services]]\nid='{id}'\nname='{id}'\nprogram='{}'\nargs={:?}\ndepends_on={deps}\nshutdown_timeout_ms=10000\n[services.env]\nORCHESTRATOR_TEST_MODE='{mode}'\nORCHESTRATOR_RELEASE='{}'\n",
            std::env::current_exe().unwrap().display(), helper_args(), release.display()
        ));
    }
    let (send, receive) = std::sync::mpsc::channel();
    let engine = Engine::observed(send);
    engine
        .open(Project::parse(folder.path().into(), &config).unwrap())
        .unwrap();
    let session = engine.current().unwrap();
    engine.control(session.id, Action::Trust, None).unwrap();
    engine.control(session.id, Action::Start, None).unwrap();
    assert!(
        session
            .states()
            .iter()
            .all(|state| state.status == Status::Running)
    );
    thread::scope(|scope| {
        scope.spawn(|| engine.control(session.id, Action::Stop, None).unwrap());
        let mut stopped = HashSet::new();
        while stopped.len() < 4 {
            let Ok(event) = receive.recv_timeout(Duration::from_secs(3)) else {
                break;
            };
            let id = session.project.services[event.index].id.as_str();
            if event.state.status == Status::Stopping && id == "db" {
                assert!(stopped.contains("worker"));
            }
            if event.state.status == Status::Stopped {
                stopped.insert(id);
            }
        }
        let snapshot = session.states();
        std::fs::write(&release, []).unwrap();
        assert_eq!(stopped, HashSet::from(["tunnel", "redis", "worker", "db"]));
        assert_eq!(snapshot[0].status, Status::Running);
        assert_eq!(snapshot[1].status, Status::Stopping);
    });
    assert!(
        session
            .states()
            .iter()
            .all(|state| state.status == Status::Stopped)
    );
}

#[test]
fn spawn_failure_blocks_dependents_and_exit_is_detected() {
    let engine = Engine::default();
    let mut fixture = project();
    fixture.services[1].program = "orchestrator_missing_program_957.exe".into();
    fixture.services[2]
        .env
        .insert("ORCHESTRATOR_TEST_MODE".into(), "exit".into());
    engine.open(fixture).unwrap();
    let session = engine.current().unwrap();
    engine.control(session.id, Action::Trust, None).unwrap();
    engine.control(session.id, Action::Start, None).unwrap();
    for _ in 0..100 {
        if !engine.active() {
            break;
        }
        thread::sleep(Duration::from_millis(30));
    }
    let states = session.states();
    for (index, code) in ["DependencyFailed", "ExecutableNotFound", "ProcessExited"]
        .iter()
        .enumerate()
    {
        assert_eq!(&states[index].error.as_ref().unwrap().code, code);
        assert_eq!(states[index].status, Status::Failed);
    }
    assert_eq!(states[2].exit_code, Some(17));
    let (_, _, lines) = session.logs.since(0);
    for (id, hint) in [
        ("app", "'db' is not running"),
        ("db", "program is installed"),
        ("other", "Stopped unexpectedly"),
    ] {
        assert!(lines.iter().any(|line| line.stream == Stream::System
            && line.service == id
            && line.text.contains(hint)));
    }
}

#[test]
fn normal_exit_has_distinct_final_event() {
    let (send, receive) = std::sync::mpsc::channel();
    let engine = Engine::observed(send);
    let mut fixture = project();
    fixture.services[2].env.clear();
    engine.open(fixture).unwrap();
    let session = engine.current().unwrap();
    engine.control(session.id, Action::Trust, None).unwrap();
    engine
        .control(session.id, Action::Start, Some("other"))
        .unwrap();
    for _ in 0..100 {
        if !engine.active() {
            break;
        }
        thread::sleep(Duration::from_millis(30));
    }
    let events = receive.try_iter().collect::<Vec<_>>();
    assert_eq!(events[0].state.status, Status::Starting);
    assert_eq!(events.last().unwrap().state.status, Status::Exited);
    assert_eq!(events.last().unwrap().state.exit_code, Some(0));
}

#[test]
fn conflicting_operations_and_shutdown() {
    let engine = Engine::default();
    engine.open(project()).unwrap();
    let session = engine.current().unwrap();
    engine.control(session.id, Action::Trust, None).unwrap();
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let _ = engine.control(session.id, Action::Start, Some("db"));
            });
        }
    });
    assert_eq!(
        session
            .logs
            .since(0)
            .2
            .iter()
            .filter(|line| line.text.starts_with("Starting"))
            .count(),
        1
    );
    assert!(engine.active());
    engine.shutdown();
    assert!(!engine.active());
    assert!(engine.control(session.id, Action::Start, None).is_err());
}

#[test]
fn bounded_redacted_log_cursor() {
    let logs = Logs::new(&project());
    for _ in 0..1100 {
        logs.push("app", Stream::Stdout, "value=eof");
    }
    let (seq, dropped, lines) = logs.since(1099);
    assert_eq!((seq, dropped, lines.len()), (1100, 100, 1));
    assert_eq!(lines[0].text, "value=•");
    for _ in 0..100 {
        logs.push("db", Stream::Stderr, &"x".repeat(8192));
    }
    assert_eq!(logs.since(0).2.len(), 64);
}

#[test]
fn profile_waits_for_fresh_log_and_reports_timeout() {
    let engine = Engine::default();
    let mut fixture = project();
    fixture.services[0].profiles.push("Development".into());
    fixture.services[1].readiness = Some("log:waiting".into());
    fixture.services[2].task = true;
    fixture.services[2].env.clear();
    engine.open(fixture).unwrap();
    let session = engine.current().unwrap();
    engine.control(session.id, Action::Trust, None).unwrap();
    engine
        .control(session.id, Action::Profile, Some("Development"))
        .unwrap();
    let states = session.states();
    assert_eq!(states[1].readiness, Readiness::Ready);
    assert_eq!(states[0].status, Status::Running);
    assert_eq!(states[2].status, Status::Stopped);
    let usage = session.usage();
    assert!(usage[1].as_ref().unwrap().peak > 0);
    assert!(usage[1].as_ref().unwrap().memory.unwrap() > 0);
    engine.control(session.id, Action::Start, None).unwrap();
    assert_eq!(session.states()[2].status, Status::Stopped);
    engine
        .control(session.id, Action::Start, Some("other"))
        .unwrap();
    for _ in 0..100 {
        if session.states()[2].pid.is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let task = &session.states()[2];
    assert_eq!(task.status, Status::Exited);
    assert_eq!(task.exit_code, Some(0));
    assert_eq!(task.retry_at, None);
    engine.control(session.id, Action::Stop, None).unwrap();
    let mut fixture = project();
    fixture.services[1].readiness = Some("log:impossible".into());
    fixture.services[1].startup_timeout_ms = Some(500);
    engine.open(fixture).unwrap();
    let session = engine.current().unwrap();
    session.logs.push("db", Stream::Stdout, "impossible");
    engine.control(session.id, Action::Trust, None).unwrap();
    engine
        .control(session.id, Action::Start, Some("app"))
        .unwrap();
    let states = session.states();
    assert_eq!(states[1].readiness, Readiness::TimedOut);
    assert_eq!(states[0].error.as_ref().unwrap().code, "DependencyFailed");
    assert!(states[1].pid.is_some());
    engine.shutdown();
}

#[test]
fn tcp_and_http_use_a_local_listener_and_require_http_success() {
    use std::io::Write;
    for kind in ["tcp", "http"] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut fixture = project();
        fixture.services[1].readiness =
            Some(format!("{kind}://{}", listener.local_addr().unwrap()));
        fixture.services[1].startup_timeout_ms = Some(3000);
        let session = Session::new(fixture);
        if kind == "http" {
            listener.set_nonblocking(true).unwrap();
            thread::scope(|scope| {
                scope.spawn(||{
                    for code in [503,200]{
                        let deadline=std::time::Instant::now()+Duration::from_secs(4);
                        loop {
                            assert!(std::time::Instant::now()<deadline);
                            if let Ok((mut socket,_))=listener.accept(){
                                socket.set_nonblocking(false).unwrap();
                                socket.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                                let mut data=[0;4096];
                                assert!(socket.read(&mut data).unwrap()>0);
                                write!(socket,"HTTP/1.1 {code} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();break;
                            }
                            thread::sleep(Duration::from_millis(10));
                        }
                    }
                });
                session.start(1);
            });
        } else {
            session.start(1);
        }
        assert_eq!(session.states()[1].readiness, Readiness::Ready);
        session.stop_all();
    }
}
