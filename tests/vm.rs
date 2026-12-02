mod support;

use support::{Env, stderr, stdout};

const CONFIG: &str = r#"
[vm]
project = "example-project"
zone = "us-central1-a"
owner = "Some Owner"
max_ttl = "6h"
"#;

fn configured() -> Env {
    let env = Env::new();
    env.write_config(CONFIG);
    env
}

#[test]
fn create_always_labels_expires_and_self_deletes() {
    let env = configured();
    let cmd = env.res_ok(&["vm", "create", "crunch", "--ttl", "2h", "--dry-run"]);
    for expected in [
        "gcloud compute instances create res-crunch",
        "--project example-project",
        "--zone us-central1-a",
        "created-by=res",
        "res-name=crunch",
        "ttl=2h",
        "owner=some-owner",
        "--max-run-duration=7200s",
        "--instance-termination-action=DELETE",
        "--provisioning-model=SPOT",
    ] {
        assert!(cmd.contains(expected), "missing {expected} in {cmd}");
    }
    assert!(!cmd.contains("--accelerator"));
}

#[test]
fn create_without_a_ttl_or_beyond_the_cap_is_refused() {
    let env = configured();
    assert!(!env.res(&["vm", "create", "crunch", "--dry-run"]).status.success());

    let out = env.res(&["vm", "create", "crunch", "--ttl", "7h", "--dry-run"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("vm.max_ttl"), "{}", stderr(&out));

    let out = env.res(&["vm", "create", "crunch", "--ttl", "soon", "--dry-run"]);
    assert!(!out.status.success());
    assert_eq!(env.calls().len(), 0);
}

#[test]
fn gpus_are_refused_until_the_user_allows_them() {
    let env = configured();
    let out = env.res(&["vm", "create", "g", "--ttl", "1h", "--gpu", "nvidia-tesla-t4:1", "--dry-run"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Ask the user"), "{}", stderr(&out));

    env.write_config(&format!("{CONFIG}allow_gpu = true\n"));
    let cmd = env.res_ok(&["vm", "create", "g", "--ttl", "1h", "--gpu", "nvidia-tesla-t4:1", "--dry-run"]);
    assert!(cmd.contains("--accelerator=type=nvidia-tesla-t4,count=1"), "{cmd}");
    assert!(cmd.contains("--maintenance-policy=TERMINATE"), "{cmd}");
}

#[test]
fn a_real_create_registers_the_vm_with_its_expiry() {
    let env = configured();
    let name = env.res_ok(&["vm", "create", "crunch", "--ttl", "1h"]);
    assert_eq!(name, "crunch\n");
    let rows: serde_json::Value = serde_json::from_str(&env.res_ok(&["registry", "--json"])).unwrap();
    let vm = &rows[0];
    assert_eq!(vm["instance"], "res-crunch");
    assert_eq!(vm["ephemeral"], true);
    assert!(vm["expires_at"].as_str().is_some());
    assert!(env.calls().iter().any(|c| c.starts_with("gcloud compute instances create res-crunch")));

    // A name already registered cannot be reused.
    assert!(!env.res(&["vm", "create", "crunch", "--ttl", "1h"]).status.success());
}

#[test]
fn rm_only_deletes_vms_that_res_created() {
    let mut env = configured();
    env.res_ok(&["add", "theirs", "--kind", "vm", "--instance", "someone-elses", "--project", "p", "--zone", "z"]);
    env.set_env("SHIM_DESCRIBE", r#"{"status":"RUNNING","labels":{"team":"x"}}"#);
    let out = env.res(&["vm", "rm", "theirs"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("not created by res"), "{}", stderr(&out));
    assert!(env.calls().iter().all(|c| !c.contains("instances delete")));

    env.set_env("SHIM_DESCRIBE", r#"{"status":"RUNNING","labels":{"created-by":"res"}}"#);
    assert_eq!(env.res_ok(&["vm", "rm", "theirs"]), "deleted theirs\n");
    assert!(env.calls().iter().any(|c| c.contains("instances delete someone-elses")));
}

#[test]
fn prune_forgets_vms_that_deleted_themselves_and_keeps_live_ones() {
    let mut env = configured();
    env.res_ok(&["vm", "create", "old", "--ttl", "1h"]);
    // The shim reports "not found" by default, as GCP does once --max-run-duration fires.
    assert_eq!(env.res_ok(&["vm", "prune"]), "unregistered old\n");
    assert_eq!(stdout(&env.res(&["registry", "--json"])).trim(), "[]");

    env.res_ok(&["vm", "create", "live", "--ttl", "1h"]);
    env.set_env("SHIM_DESCRIBE", r#"{"status":"RUNNING","labels":{"created-by":"res"}}"#);
    assert_eq!(env.res_ok(&["vm", "prune"]), "");
    assert!(stdout(&env.res(&["registry"])).contains("live"));
}

#[test]
fn remove_refuses_vms_that_vm_rm_owns() {
    let env = configured();
    env.res_ok(&["vm", "create", "crunch", "--ttl", "1h"]);
    let out = env.res(&["remove", "crunch"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("res vm rm"), "{}", stderr(&out));
}
