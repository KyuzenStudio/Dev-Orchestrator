use super::*;
const TIMEOUT: Duration = Duration::from_secs(10);
use std::{env, fs, io::Write, sync::mpsc};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
};

pub(crate) fn helper_args() -> [&'static str; 3] {
    ["--exact", "process::tests::fixture", "--nocapture"]
}

fn helper(mode: &str) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(helper_args())
        .env("ORCHESTRATOR_TEST_MODE", mode);
    command
}

#[test]
fn fixture() {
    match env::var("ORCHESTRATOR_TEST_MODE").as_deref() {
        Ok("probe") => {
            assert!(env::args().any(|arg| arg == "two words \"quoted\""));
            assert!(env::current_dir().unwrap().ends_with("test with spaces"));
            eprintln!("probe error");
            println!("probe {}", env::var("PROBE_VALUE").unwrap());
            std::process::exit(37);
        }
        Ok("tree") => {
            let mut child = helper("sleep").spawn().unwrap();
            println!("descendant={}", child.id());
            child.wait().unwrap();
        }
        Ok("sleep") => thread::sleep(Duration::from_secs(30)),
        Ok("owner") => {
            let managed = Process::spawn(helper("sleep"), TIMEOUT, |_, _| {}).unwrap();
            println!("owned={}", managed.id());
            io::stdin().read_to_end(&mut Vec::new()).unwrap();
            std::process::exit(12);
        }
        Ok("eof") => {
            println!("waiting");
            eprintln!("diagnostic");
            io::stdin().read_to_end(&mut Vec::new()).unwrap();
        }
        Ok("exit") => {
            thread::sleep(Duration::from_millis(750));
            std::process::exit(17);
        }
        Ok("flood") => {
            for _ in 0..4000 {
                println!("{}", "a".repeat(100));
                eprintln!("{}", "b".repeat(100));
            }
            io::stdout().write_all(&[0xff; 9000]).unwrap();
        }
        _ => {}
    }
}

#[test]
fn native_args_cwd_env_streams_and_exit() {
    let cwd = env::temp_dir()
        .join(format!("orchestrator-{}", std::process::id()))
        .join("test with spaces");
    fs::create_dir_all(&cwd).unwrap();
    let mut command = helper("probe");
    command
        .current_dir(&cwd)
        .arg("two words \"quoted\"")
        .env("PROBE_VALUE", "hello");
    let (send, receive) = mpsc::channel();
    let mut process = Process::spawn(command, TIMEOUT, move |stream, text| {
        send.send((stream, text.to_owned())).unwrap()
    })
    .unwrap();
    assert_eq!(process.child.wait().unwrap().code(), Some(37));
    let lines: Vec<_> = receive.iter().collect();
    assert!(lines.contains(&(Stream::Stdout, "probe hello".into())));
    assert!(lines.contains(&(Stream::Stderr, "probe error".into())));
    fs::remove_dir(&cwd).unwrap();
    fs::remove_dir(cwd.parent().unwrap()).unwrap();
}

#[test]
fn abnormal_owner_exit_closes_job() {
    use std::io::{BufRead, BufReader};
    let mut owner = helper("owner")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = BufReader::new(owner.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .find_map(|line| line.strip_prefix("owned=")?.parse::<u32>().ok())
        .unwrap();
    unsafe {
        let owned = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        assert!(!owned.is_null());
        drop(owner.stdin.take());
        assert_eq!(owner.wait().unwrap().code(), Some(12));
        assert_eq!(WaitForSingleObject(owned, 3000), 0);
        CloseHandle(owned);
    }
}

#[test]
fn forced_stop_kills_only_owned_tree() {
    let mut other = Process::spawn(helper("eof"), TIMEOUT, |_, _| {}).unwrap();
    let (send, receive) = mpsc::channel();
    let mut tree = Process::spawn(helper("tree"), TIMEOUT, move |_, text| {
        if let Some(id) = text.strip_prefix("descendant=") {
            send.send(id.parse::<u32>().unwrap()).unwrap();
        }
    })
    .unwrap();
    let id = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    unsafe {
        let descendant = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
        assert!(!descendant.is_null());
        let (_, peak, current) = tree.usage().unwrap();
        assert!(peak > 0 && current.unwrap() > 0);
        assert!(tree.stop(Duration::from_millis(50)).unwrap().1);
        assert_eq!(WaitForSingleObject(descendant, 3000), 0);
        CloseHandle(descendant);
    }
    assert!(other.poll().unwrap().is_none());
    assert!(!other.stop(Duration::from_secs(3)).unwrap().1);
}

#[test]
fn startup_timeout_and_partial_output() {
    let error = Process::spawn(helper("eof"), Duration::ZERO, |_, _| {})
        .err()
        .unwrap();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    let (sender, receiver) = mpsc::channel();
    drain(&b"one\r\ntwo\xff"[..], Stream::Stdout, |_, line| {
        sender.send(line.to_owned()).unwrap()
    });
    assert_eq!(receiver.try_iter().collect::<Vec<_>>(), ["one", "two�"]);
}

#[test]
fn pipe_pressure_is_bounded() {
    let (send, receive) = mpsc::channel();
    let mut process = Process::spawn(helper("flood"), TIMEOUT, move |stream, line| {
        send.send((stream, line.len())).unwrap()
    })
    .unwrap();
    assert!(!process.stop(Duration::from_secs(10)).unwrap().1);
    let output: Vec<_> = receive.iter().collect();
    assert!(output.len() > 8000);
    assert!(output.iter().all(|(_, size)| *size <= 8192));
    assert!(output.iter().any(|(stream, _)| *stream == Stream::System));
}
