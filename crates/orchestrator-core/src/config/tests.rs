use super::*;

const SAMPLE: &str = r#"version = 1
name = "Demo"
[project]
[[services]]
id = "app"
name = "App"
endpoint = "https://localhost:7100"
program = "demo"
args = ["two words"]
depends_on = ["db"]
[services.env]
TOKEN = "private-token-175"
[[services]]
id = "db"
name = "Database"
program = "demo"
cwd = "."
[services.env]
TOKEN = "two"
[[services]]
id = "extra"
name = "Extra"
program = "demo"
"#;

#[test]
fn profiles_and_checks_round_trip_and_reject_unsafe_probes() {
    let form = FormDocument::read(SAMPLE).unwrap();
    let mut service = form.services[0].clone();
    service.profiles = vec!["Testing webhook".into()];
    service.readiness = Some("http://localhost:3000/health".into());
    service.restart_limit = 3;
    let text = form.render("Demo", Some((Some(0), &service))).unwrap();
    assert_eq!(FormDocument::read(&text).unwrap().services[0], service);
    let parse = |text: &str| Project::parse(std::env::current_dir().unwrap(), text);
    let project = parse(&text).unwrap();
    assert_eq!(
        project
            .selection(crate::Action::Profile, Some("Testing webhook"))
            .unwrap(),
        HashSet::from([0, 1])
    );
    for check in [
        "http://remote.test:80",
        "tcp://localhost:0",
        "log: ",
        "http://localhost:80@evil:80",
    ] {
        assert!(parse(&text.replace("http://localhost:3000/health", check)).is_err());
    }
    assert!(parse(&text.replace("restart_limit = 3", "task = true")).is_err());
}

#[test]
fn form_creates_services_with_literal_values_and_no_placeholder() {
    let text = FormDocument::empty("Demo");
    let form = FormDocument::read(&text).unwrap();
    assert!(form.services.is_empty());
    let api = Service {
        id: "api".into(),
        name: "My API".into(),
        program: "dotnet".into(),
        args: vec![
            "run".into(),
            "--project".into(),
            r".\folder with spaces\app".into(),
            "".into(),
        ],
        env: BTreeMap::from([("DEMO".into(), "value = \"quoted\"".into())]),
        endpoint: crate::Endpoint::parse("https://localhost:7000"),
        startup_timeout_ms: Some(2000),
        shutdown_timeout_ms: Some(1000),
        ..Default::default()
    };
    let text = form.render("New name", Some((None, &api))).unwrap();
    assert!(text.contains("[[services]]"), "{text}");
    let form = FormDocument::read(&text).unwrap();
    assert_eq!(form.services, std::slice::from_ref(&api));
    assert!(form.render("Demo", Some((None, &api))).is_err());
    let web = Service {
        id: "web".into(),
        name: "Web".into(),
        program: "bun".into(),
        depends_on: vec!["api".into()],
        ..Default::default()
    };
    let text = form.render("New name", Some((None, &web))).unwrap();
    let project = Project::parse(std::env::current_dir().unwrap(), &text).unwrap();
    assert_eq!(project.name, "New name");
    assert_eq!(project.levels, [vec![0], vec![1]]);
}

#[test]
fn duplicate_is_a_new_draft_with_distinct_ids_and_unchanged_dependencies() {
    let source = SAMPLE.replace("program = \"demo\"", "program = 'demo' # keep me");
    let form = FormDocument::read(&source).unwrap();
    let copy = form.duplicate_service(0).unwrap();
    assert_eq!(
        copy,
        Service {
            id: "app-copy".into(),
            name: "App (copy)".into(),
            ..form.services[0].clone()
        }
    );
    assert_eq!(form.render("Demo", None).unwrap(), source);
    let updated = form.render("Demo", Some((None, &copy))).unwrap();
    assert!(updated.contains("# keep me"));
    let draft = FormDocument::read(&updated).unwrap();
    assert_eq!(draft.services[..3], form.services);
    assert_eq!(draft.services[3], copy);
    assert_eq!(draft.duplicate_service(0).unwrap().id, "app-copy-2");
    assert_eq!(draft.duplicate_service(0).unwrap().name, "App (copy 2)");
    assert!(draft.duplicate_service(4).is_err());
    Project::parse(std::env::current_dir().unwrap(), &updated).unwrap();
}

#[test]
fn duplicate_respects_id_length_and_project_size_limits() {
    let mut form = FormDocument::read(SAMPLE).unwrap();
    form.services[0].id = "a".repeat(64);
    let first = form.duplicate_service(0).unwrap();
    assert_eq!(first.id.len(), 64);
    assert!(first.id.ends_with("-copy"));
    form.services.push(first);
    let second = form.duplicate_service(0).unwrap();
    assert_eq!(second.id.len(), 64);
    assert!(second.id.ends_with("-copy-2"));
    form.services.resize(64, Service::default());
    assert!(form.duplicate_service(0).is_err());
}

#[test]
fn form_edits_preserve_comments_env_and_dependencies() {
    let text = SAMPLE.replace("name = \"Database\"", "name = 'Database' # keep me");
    let form = FormDocument::read(&text).unwrap();
    assert_eq!(form.render("Demo", None).unwrap(), text);
    let mut database = form.services[1].clone();
    database.id = "storage".into();
    database.name = "Storage".into();
    database.env.insert("MODE".into(), "dev".into());
    let updated = form.render("Demo", Some((Some(1), &database))).unwrap();
    assert!(updated.contains("# keep me"));
    assert!(updated.contains("[project]"));
    let updated = FormDocument::read(&updated).unwrap();
    assert_eq!(updated.services[1], database);
    assert_eq!(updated.services[0].depends_on, ["storage"]);
    assert_eq!(updated.services[0].env, form.services[0].env);
    assert_eq!(updated.services[2], form.services[2]);
}

#[test]
fn round_trip_and_plan() {
    let config: Config = toml::from_str(SAMPLE).unwrap();
    let encoded = toml::to_string(&config).unwrap();
    assert_eq!(config, toml::from_str(&encoded).unwrap());
    let root = std::env::current_dir().unwrap();
    let project = Project::parse(root.clone(), &encoded).unwrap();
    assert_eq!(project.levels, [vec![1, 2], vec![0]]);
    assert_eq!(project.services[0].env["TOKEN"], "private-token-175");
    assert_eq!(
        project.services[0].endpoint.as_ref().unwrap().address(),
        "localhost:7100"
    );
    assert!(project.services[1].endpoint.is_none());
    assert_eq!(project.services[1].env["TOKEN"], "two");
    assert_eq!(project.services[0].cwd.as_deref(), root.to_str());
}

#[test]
fn configuration_errors_identify_the_fix_without_echoing_values() {
    for (old, new, expected) in [
        ("demo", "", "Service 'app': The program field is empty"),
        ("program = \"demo\"", "", "program = \"dotnet\""),
        ("version = 1", "", "Add version = 1"),
        (
            "args = [\"two words\"]",
            "args = 'private-value'",
            "args = [\"run\", \"dev\"]",
        ),
        ("version = 1", "version = ?", "Line 1:"),
        (
            "[\"db\"]",
            "['database']",
            "Service 'app': depends_on lists 'database'",
        ),
        (
            "TOKEN = \"private-token-175\"",
            "TOKEN = ['private-value']",
            "environment values",
        ),
        (
            "endpoint = \"https://localhost:7100\"",
            "endpoint = 'private-value'",
            "localhost:3000",
        ),
        ("[\"db\"]", "['db', 'db']", "remove the repeated entry 'db'"),
        (
            "cwd = \".\"",
            "cwd = 'not-a-real-dir-965'",
            "Service 'db': The folder in cwd",
        ),
    ] {
        let text = SAMPLE.replacen(old, new, 1);
        let error = Project::parse(std::env::current_dir().unwrap(), &text)
            .err()
            .unwrap();
        assert!(error.message.contains(expected), "{old}: {}", error.message);
        assert!(!error.message.contains("private-value"));
        assert!(!error.message.contains(error.code));
    }
}

#[test]
fn analyzer_maps_repeated_fields_to_their_own_service_and_skips_comments() {
    let text = SAMPLE
        .replace("name = \"Database\"", "name = '🖨 Printer'\n# program = ''")
        .replace("cwd = \".\"", "cwd = '.'\nshutdown_timeout_ms = 0")
        .replace("program = \"demo\"\ncwd", "program = \"\" # required\ncwd")
        .replace('\n', "\r\n");
    let issues = analyze(std::env::current_dir().unwrap(), &text);
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert_eq!(&text[issues[0].range.clone()], "program = \"\"");
    assert!(issues[0].message.contains("'db'"));
    assert_eq!(&text[issues[1].range.clone()], "shutdown_timeout_ms = 0");
    assert!(analyze(std::env::current_dir().unwrap(), SAMPLE).is_empty());
}

#[test]
fn analyzer_marks_syntax_and_dependency_errors_without_exposing_secrets() {
    for (text, expected) in [
        (SAMPLE.replace("[\"db\"]", "['missing']"), "depends_on"),
        (
            SAMPLE.replace("cwd = \".\"", "depends_on = ['app']"),
            "depends_on",
        ),
        (SAMPLE.replace("id = \"extra\"", "id = 'app'"), "id = 'app'"),
        (SAMPLE.replace("version = 1", "version = ?"), "?"),
        (SAMPLE.replace("program = \"demo\"", ""), "[[services]]"),
    ] {
        let issues = analyze(std::env::current_dir().unwrap(), &text);
        assert!(
            text[issues[0].range.clone()].contains(expected),
            "{issues:?}"
        );
        assert!(!issues[0].message.contains("private-token-175"));
    }
}

#[test]
fn invalid_projects() {
    for (old, new, code) in [
        (
            "https://localhost:7100",
            "javascript:alert(1)",
            "ConfigParse",
        ),
        ("version = 1", "version = 2", "ConfigValidation"),
        ("[[services]]", "[", "ConfigParse"),
        ("id = \"app\"", "id = \"db\"", "ConfigValidation"),
        ("[\"db\"]", "[\"missing\"]", "ConfigValidation"),
        ("[\"db\"]", "[\"db\", \"db\"]", "ConfigValidation"),
        ("cwd = \".\"", "depends_on = ['app']", "DependencyCycle"),
        (
            "cwd = \".\"",
            "cwd = 'not-a-real-dir-965'",
            "WorkingDirectoryNotFound",
        ),
        ("cwd = \".\"", "startup_timeout_ms = 0", "ConfigValidation"),
        (
            "cwd = \".\"",
            "shutdown_timeout_ms = 300001",
            "ConfigValidation",
        ),
        ("demo", "", "ConfigValidation"),
        ("demo", "bad.CmD", "ConfigValidation"),
        ("TOKEN", "'A=B'", "ConfigValidation"),
        ("TOKEN", "unknown\n", "ConfigParse"),
    ] {
        let error = Project::parse(std::env::current_dir().unwrap(), &SAMPLE.replace(old, new))
            .err()
            .unwrap();
        assert_eq!(error.code, code, "{new}");
        assert!(!error.message.contains("private-token-175"));
    }
}
