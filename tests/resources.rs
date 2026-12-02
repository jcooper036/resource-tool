mod support;

use std::net::TcpListener;

use support::{Env, free_port, stderr, stdout};

#[test]
fn whoami_names_the_host_this_machine_reports_itself_as() {
    let env = Env::new();
    env.add_hosts(free_port());
    assert_eq!(env.res_ok(&["whoami"]), "box\n");
}

#[test]
fn whoami_on_an_unknown_machine_says_how_to_register_it() {
    let mut env = Env::new();
    env.add_hosts(free_port());
    env.set_env("RES_HOSTNAME", "stranger");
    let out = env.res(&["whoami"]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("stranger"), "{err}");
    assert!(err.contains("--hostname"), "{err}");
}

#[test]
fn status_separates_self_reachable_and_unreachable_hosts() {
    let env = Env::new();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    env.add_hosts(listener.local_addr().unwrap().port());
    env.res_ok(&["add", "gone", "--kind", "host", "--address", "127.0.0.1", "--port", &free_port().to_string()]);

    let rows: serde_json::Value = serde_json::from_str(&env.res_ok(&["status", "--json"])).unwrap();
    let state = |name: &str| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap()["state"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(state("box"), "self");
    assert_eq!(state("peer"), "up");
    assert_eq!(state("gone"), "down");

    assert!(env.res(&["check", "peer"]).status.success());
    assert!(!env.res(&["check", "gone"]).status.success());
}

#[test]
fn ensure_reports_an_unreachable_host_instead_of_hanging() {
    let env = Env::new();
    env.res_ok(&["add", "gone", "--kind", "host", "--address", "127.0.0.1", "--port", &free_port().to_string()]);
    let out = env.res(&["ensure", "gone", "--timeout", "1"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("unreachable"), "{}", stderr(&out));
    assert_eq!(stdout(&out), "");
}

#[test]
fn add_rejects_flags_that_belong_to_another_kind() {
    let env = Env::new();
    let out = env.res(&["add", "b", "--kind", "bucket", "--uri", "gs://x", "--address", "somewhere"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("--address"), "{}", stderr(&out));

    let out = env.res(&["add", "b", "--kind", "bucket", "--uri", "gs://x/with/path"]);
    assert!(!out.status.success(), "a bucket uri carries no path");
}

#[test]
fn a_spec_whose_name_disagrees_with_its_file_is_refused() {
    let env = Env::new();
    env.res_ok(&["add", "one", "--kind", "host", "--address", "somewhere"]);
    let dir = env.home.path().join("resources");
    std::fs::rename(dir.join("one.toml"), dir.join("two.toml")).unwrap();
    let out = env.res(&["registry"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("must match file name"), "{}", stderr(&out));
}

#[test]
fn registry_json_lists_what_was_added() {
    let env = Env::new();
    env.add_hosts(free_port());
    env.add_bucket();
    let rows: serde_json::Value = serde_json::from_str(&env.res_ok(&["registry", "--json"])).unwrap();
    let names: Vec<&str> = rows.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["box", "peer", "shared"]);
}
