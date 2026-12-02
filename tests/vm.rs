mod support;

use support::{Env, stderr, stdout};

const CONFIG: &str = r#"
[vm]
project = "example-project"
zone = "us-central1-a"
owner = "Some Owner"

[pool.small]
max = 2
machine_type = "e2-standard-4"
max_ttl = "6h"
"#;

const GPU_POOL: &str = r#"
[pool.gpu]
max = 1
machine_type = "n1-standard-8"
disk_gb = 200
spot = false
gpu = "nvidia-tesla-t4:1"
max_ttl = "2h"
"#;

fn configured() -> Env {
    let env = Env::new();
    env.write_config(CONFIG);
    env
}

fn instance(name: &str, pool: &str) -> String {
    format!(r#"{{"name":"res-{name}","labels":{{"created-by":"res","res-name":"{name}","res-pool":"{pool}"}}}}"#)
}

#[test]
fn create_always_labels_expires_and_self_deletes() {
    let env = configured();
    let cmd = env.res_ok(&["vm", "create", "crunch", "--ttl", "2h", "--dry-run"]);
    for expected in [
        "gcloud compute instances create res-crunch",
        "--project example-project",
        "--zone us-central1-a",
        "--machine-type=e2-standard-4",
        "--boot-disk-size=50GB",
        "created-by=res",
        "res-name=crunch",
        "res-pool=small",
        "ttl=2h",
        "owner=some-owner",
        "--max-run-duration=7200s",
        "--instance-termination-action=DELETE",
        "--metadata=block-project-ssh-keys=TRUE",
        "--provisioning-model=SPOT",
    ] {
        assert!(cmd.contains(expected), "missing {expected} in {cmd}");
    }
    assert!(!cmd.contains("--accelerator"));
}

#[test]
fn create_without_a_ttl_or_beyond_the_pool_cap_is_refused() {
    let env = configured();
    assert!(!env.res(&["vm", "create", "crunch", "--dry-run"]).status.success());

    let out = env.res(&["vm", "create", "crunch", "--ttl", "7h", "--dry-run"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("max_ttl of pool 'small'"), "{}", stderr(&out));

    let out = env.res(&["vm", "create", "crunch", "--ttl", "soon", "--dry-run"]);
    assert!(!out.status.success());
    assert_eq!(env.calls().len(), 0);
}

#[test]
fn a_pool_fixes_the_shape_and_the_cli_cannot_change_it() {
    let env = Env::new();
    env.write_config(&format!("{CONFIG}{GPU_POOL}"));
    let cmd = env.res_ok(&["vm", "create", "g", "--pool", "gpu", "--ttl", "1h", "--dry-run"]);
    for expected in [
        "--machine-type=n1-standard-8",
        "--boot-disk-size=200GB",
        "res-pool=gpu",
        "--accelerator=type=nvidia-tesla-t4,count=1",
        "--maintenance-policy=TERMINATE",
    ] {
        assert!(cmd.contains(expected), "missing {expected} in {cmd}");
    }
    assert!(!cmd.contains("--provisioning-model=SPOT"), "{cmd}");
    // The gpu pool's own ttl cap applies, not the small pool's.
    assert!(!env.res(&["vm", "create", "g", "--pool", "gpu", "--ttl", "3h", "--dry-run"]).status.success());
    for flag in ["--machine-type", "--gpu", "--disk-gb", "--no-spot"] {
        assert!(!env.res(&["vm", "create", "g", "--pool", "gpu", "--ttl", "1h", flag, "x", "--dry-run"]).status.success());
    }
}

#[test]
fn the_pool_must_be_unambiguous_and_defined() {
    let env = Env::new();
    env.write_config(&format!("{CONFIG}{GPU_POOL}"));
    let out = env.res(&["vm", "create", "x", "--ttl", "1h", "--dry-run"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("--pool (gpu, small)"), "{}", stderr(&out));

    let out = env.res(&["vm", "create", "x", "--pool", "huge", "--ttl", "1h", "--dry-run"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("no pool 'huge'"), "{}", stderr(&out));

    env.write_config("[vm]\nproject = \"p\"\nzone = \"z\"\n");
    let out = env.res(&["vm", "create", "x", "--ttl", "1h", "--dry-run"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("no pools defined"), "{}", stderr(&out));
    assert_eq!(env.calls().len(), 0);
}

#[test]
fn a_full_pool_refuses_creation_and_other_pools_do_not_count() {
    let mut env = Env::new();
    env.write_config(&format!("{CONFIG}{GPU_POOL}"));
    let full = format!("[{},{}]", instance("a", "small"), instance("b", "small"));
    env.set_env("SHIM_LIST", &full);
    let out = env.res(&["vm", "create", "c", "--pool", "small", "--ttl", "1h"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("pool 'small' is full (2/2)"), "{}", stderr(&out));
    assert!(env.calls().iter().all(|c| !c.contains("instances create")));

    // The same instances leave the gpu pool untouched.
    assert_eq!(env.res_ok(&["vm", "create", "g", "--pool", "gpu", "--ttl", "1h"]), "g\n");

    // One slot free in small: allowed.
    env.set_env("SHIM_LIST", &format!("[{}]", instance("a", "small")));
    assert_eq!(env.res_ok(&["vm", "create", "c", "--pool", "small", "--ttl", "1h"]), "c\n");
}

#[test]
fn config_with_the_old_global_vm_shape_is_rejected() {
    let env = Env::new();
    env.write_config("[vm]\nproject = \"p\"\nzone = \"z\"\nmachine_type = \"e2-micro\"\n");
    let out = env.res(&["vm", "ls"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("machine_type"), "{}", stderr(&out));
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
