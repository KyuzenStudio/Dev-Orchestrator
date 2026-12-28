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
