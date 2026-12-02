mod support;

use std::net::TcpListener;

use sha2::{Digest, Sha256};
use support::{Env, stderr, stdout};

/// Every test file holds this, so the peer shim reports its hash by default and copies verify.
const PAYLOAD: &str = "payload";

/// An environment with this machine, a reachable peer and a bucket.
fn fleet() -> (Env, TcpListener, u16) {
    let mut env = Env::new();
    env.set_env("SHIM_SHA", &format!("{:x}", Sha256::digest(PAYLOAD)));
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    env.add_hosts(port);
    env.add_bucket();
    (env, listener, port)
}

fn file_in(env: &Env, name: &str) -> String {
    let path = env.home.path().join(name);
    std::fs::write(&path, PAYLOAD).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn push_to_a_peer_uses_batch_scp_on_its_port_and_prints_where_it_landed() {
    let (env, _peer, port) = fleet();
    let file = file_in(&env, "f.txt");
    let out = env.res(&["cp", "--force", &file, "peer:Downloads/"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "peer:Downloads/f.txt\n");
    let calls = env.calls();
    let scp = calls.iter().find(|c| c.starts_with("scp ")).expect("scp ran");
    assert!(scp.contains("-o BatchMode=yes"), "{scp}");
    assert!(scp.contains(&format!("-P {port}")), "{scp}");
    assert!(scp.ends_with(&format!("{file} tester@127.0.0.1:Downloads/f.txt")), "{scp}");
}

#[test]
fn copy_refuses_to_overwrite_unless_forced() {
    let (mut env, _peer, _) = fleet();
    env.set_env("SHIM_TEST_E", "0"); // `test -e` on the peer says the file exists
    let file = file_in(&env, "f.txt");
    let out = env.res(&["cp", &file, "peer:Downloads/"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("already exists"), "{}", stderr(&out));
    assert!(env.calls().iter().all(|c| !c.starts_with("scp ")), "nothing may be copied");

    assert!(env.res(&["cp", "--force", &file, "peer:Downloads/"]).status.success());
    assert!(env.calls().iter().any(|c| c.starts_with("scp ")));
}

#[test]
fn a_sleeping_peer_fails_fast_and_points_at_the_bucket() {
    let env = Env::new();
    env.add_hosts(support::free_port()); // nothing is listening there
    let file = file_in(&env, "f.txt");
    let out = env.res(&["cp", &file, "peer:Downloads/"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("res put"), "{}", stderr(&out));
    assert!(env.calls().is_empty(), "no transfer tool may start");
}

#[test]
fn a_changed_checksum_after_the_copy_is_an_error() {
    let (mut env, _peer, _) = fleet();
    env.set_env("SHIM_SHA", &"ab".repeat(32)); // the peer reports a different hash
    let file = file_in(&env, "f.txt");
    let out = env.res(&["cp", "--force", &file, "peer:Downloads/f.txt"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("checksum mismatch"), "{}", stderr(&out));
}

#[test]
fn peer_to_bucket_goes_through_a_local_staging_directory() {
    let (env, _peer, _) = fleet();
    let out = env.res(&["cp", "--dry-run", "peer:out/result.csv", "shared:runs/"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let lines: Vec<String> = stdout(&out).lines().map(str::to_string).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("scp ") && lines[0].contains("tester@127.0.0.1:out/result.csv"), "{}", lines[0]);
    assert!(lines[1].starts_with("gcloud storage cp ") && lines[1].ends_with("gs://example-shared/runs/result.csv"), "{}", lines[1]);
    let staged_from_first = lines[0].split_whitespace().last().unwrap();
    assert!(lines[1].contains(staged_from_first), "second leg reads what the first wrote");
}

#[test]
fn a_bucket_name_is_a_gs_prefix_and_existing_objects_are_protected() {
    let (mut env, _peer, _) = fleet();
    let file = file_in(&env, "f.txt");
    let out = env.res(&["cp", &file, "shared:a/b.txt"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "gs://example-shared/a/b.txt\n");

    env.set_env("SHIM_GS_EXISTS", "1");
    let out = env.res(&["cp", &file, "shared:a/b.txt"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("already exists"), "{}", stderr(&out));
}

#[test]
fn put_files_under_project_and_date_or_an_explicit_path() {
    let (env, _peer, _) = fleet();
    let file = file_in(&env, "plot.png");
    let out = env.res_ok(&["put", &file, "--project", "demo"]);
    let today = date_folder(&out);
    assert!(out.starts_with("gs://example-shared/demo/"), "{out}");
    assert!(out.trim_end().ends_with("/plot.png"), "{out}");
    assert_eq!(today.len(), 10, "folder is a yyyy-mm-dd date: {out}");

    let out = env.res_ok(&["put", &file, "--path", "fixed/place"]);
    assert_eq!(out, "gs://example-shared/fixed/place/plot.png\n");
}

fn date_folder(url: &str) -> String {
    url.trim_start_matches("gs://example-shared/demo/")
        .split('/')
        .next()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn a_colon_path_must_name_a_registered_resource_or_start_with_dot_slash() {
    let (env, _peer, _) = fleet();
    let file = file_in(&env, "f.txt");
    let out = env.res(&["cp", &file, "typo:Downloads/"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("not a registered resource"), "{}", stderr(&out));

    let out = env.res(&["cp", "--dry-run", "./odd:name", "shared:x/"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("./odd:name"));
}

#[test]
fn both_ends_on_this_machine_is_not_a_job_for_res() {
    let (env, _peer, _) = fleet();
    let out = env.res(&["cp", "/tmp/a", "box:/tmp/b"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("use cp"), "{}", stderr(&out));
}

#[test]
fn run_passes_the_remote_exit_status_through() {
    let (mut env, _peer, _) = fleet();
    env.set_env("SHIM_SSH_EXIT", "7");
    let out = env.res(&["run", "peer", "--", "false"]);
    assert_eq!(out.status.code(), Some(7));
}

#[test]
fn run_quotes_arguments_for_the_remote_shell() {
    let (env, _peer, _) = fleet();
    env.res_ok(&["run", "peer", "--", "echo", "a b", "it's"]);
    let calls = env.calls();
    let ssh = calls.iter().find(|c| c.starts_with("ssh ")).expect("ssh ran");
    assert!(ssh.contains("-o BatchMode=yes"), "{ssh}");
    assert!(ssh.ends_with(r#"tester@127.0.0.1 -- echo 'a b' 'it'\''s'"#), "{ssh}");
}

#[test]
fn run_on_this_machine_runs_locally_without_ssh() {
    let (env, _peer, _) = fleet();
    assert_eq!(env.res_ok(&["run", "box", "--", "echo", "hello there"]), "hello there\n");
    assert!(env.calls().is_empty());
}

#[test]
fn copying_into_a_new_remote_folder_creates_it_first() {
    let (env, _peer, _) = fleet();
    let file = file_in(&env, "f.txt");
    let out = env.res(&["cp", &file, "peer:fresh/sub/"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let calls = env.calls();
    let mkdir = calls.iter().position(|c| c.starts_with("ssh ") && c.ends_with("-- mkdir -p fresh/sub/")).expect("mkdir ran");
    let scp = calls.iter().position(|c| c.starts_with("scp ")).expect("scp ran");
    assert!(mkdir < scp, "the folder must exist before the copy: {calls:?}");

    // A directory copy into a missing parent behaves the same, and `peer:` alone is the login directory.
    let out = env.res(&["cp", "-r", env.home.path().to_str().unwrap(), "peer:"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(env.calls().iter().any(|c| c.ends_with("-- mkdir -p ./")), "{:?}", env.calls());
}

#[test]
fn a_remote_home_path_with_spaces_still_expands_its_tilde() {
    let (env, _peer, _) = fleet();
    let file = file_in(&env, "f.txt");
    env.res_ok(&["cp", &file, "peer:~/my folder/f.txt"]);
    let calls = env.calls();
    // Quoting the whole path would stop the remote shell expanding `~`, so the existence and hash
    // checks would look at a file literally named "~" and report nothing there.
    assert!(calls.iter().any(|c| c.ends_with("-- test -e ~/'my folder/f.txt'")), "{calls:?}");
    assert!(calls.iter().any(|c| c.contains("sha256sum -- ~/'my folder/f.txt'")), "{calls:?}");
}
