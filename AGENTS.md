# Resource Tool

`res` is for working across several machines. A resource is a thing work can live on or move through: a host (a laptop, a desktop, a server reached with ssh), a bucket (`gs://...`), or a VM (reached with `gcloud compute`).

It answers "which machine am I, what else exists, and is it up", moves files between any two resources, runs commands on them, and creates short-lived VMs with cost guardrails.

`res` is a router. It does not reimplement ssh, scp or gcloud. It owns the registry, the naming, the safety checks and the one-line interface, and shells out to the real tools for the transfer.

## Scope
- yes: identify resources, probe whether they are usable, copy between them, run commands on them, create and delete ephemeral VMs
- no: keep tunnels alive (`tun`), host services on localhost (`ser`), sync a repository (use git), schedule jobs

## No company or personal data in this repo
This repository is public and open source. It holds code and generic documentation only. Machine names, addresses, bucket names, project ids, zones and service accounts live in the user's state directory (`~/.res`), which is never committed. Examples use invented names (`my-laptop`, `example-shared-bucket`, `example-project`). Do not put a real name in code, tests, docs, or commit messages.

## CMD interface
- `res` alone is `res --help`; every command has `-h`
- `whoami [--json]` name of the registered host this machine is. Non-zero if none matches
- `registry [--json]` registered resources, no network
- `status [--json]` (alias `ls`) probe every resource in parallel: `self`, `up`, `down`, `stopped`, `missing`, `error`
- `show <name> [--json]` spec, live probe, how it is reached, VM labels and address, and for a reachable host the free space on its home volume (`df -Pk $HOME`, run locally for this machine and over ssh for a peer)
- `check <name>` exit 0 only if usable now (`self` or `up`)
- `ensure <name> [--timeout]` host: wait briefly and print the ssh target. VM: start if stopped, wait until ssh works, print the address. Bucket: verify access and print the uri
- `run <name> [--dry-run] -- <command...>` run where the resource is; the remote exit code passes through
- `cp <src> <dst> [-r] [-f] [--dry-run]` between this machine, hosts, VMs and buckets. Prints where the data landed
- `put <file...> [--bucket] [--project | --path] [--dry-run]` upload to `<bucket>/<project>/<yyyy-mm-dd>/` and print the URLs
- `add` / `remove` registry edits, flags only (never interactive). `remove` does not touch the resource
- `vm create <name> --ttl <dur> ...`, `vm ls`, `vm rm <name>`, `vm prune`
- `update` rebuilds and reinstalls from the source checkout (`git pull --ff-only` first)

## Resource spec
One `<name>.toml` per resource in `~/.res/resources/`; the name must match the file name. Fields by kind:
- host: `address` (required), `user`, `port`, `hostnames` (what the machine calls itself, for `whoami`)
- bucket: `uri` (`gs://name`, no path), `default` (the bucket `put` uses)
- vm: `instance`, `project`, `zone` (required), `iap`, `ephemeral`, `expires_at`
- any: `description`, `cpus`, `memory_gb`, `disk_gb`, `gpu`

`~/.res/config.toml` holds `[vm]` (shared by every VM: project, zone, image, `owner`, `service_account`, `network`, `iap`) and `[pool.<name>]` tables. A pool is a kind of VM and how many may exist at once: `max` and `machine_type` (required), `disk_gb`, `spot`, `max_ttl`, `gpu` (`TYPE:COUNT`).

## Transfer rules (`transfer.rs`)
- An endpoint is `NAME:path`, `gs://...`, or a local path. A host that is this machine is a local path
- At least one end local, or both ends buckets: one tool call (`scp`, `gcloud compute scp`, `gcloud storage cp`). Otherwise stage through a local temp directory, two calls
- `-r` treats the destination as the parent directory; a trailing `/` or an existing local directory means "into"
- Never overwrite: the final path is checked first (`test -e`, `gcloud storage ls`, local metadata); `--force` overrides
- Hosts get a TCP preflight so a sleeping machine fails in 3 seconds with advice instead of hanging
- After a single-file copy, sha256 is compared when both ends can compute one. Buckets cannot, and gcloud validates its own transfers
- `--dry-run` prints the exact tool commands and runs nothing

## VM guardrails (`commands/vm.rs`)
- `--pool` picks a pool (optional when exactly one is defined). A pool fixes the shape; `vm create` has no flags for machine type, disk, gpu or spot
- `--ttl` is required, at most the pool's `max_ttl`. The VM gets `--max-run-duration` and `--instance-termination-action=DELETE`, so it deletes itself
- Capacity: `vm create` counts live `created-by=res,res-pool=<pool>` instances in the project and refuses at `max`. Deleted and preempted VMs stop counting. Concurrent creates can race past `max` by one; accepted. `--dry-run` makes no gcloud call, so it does not check capacity
- Every VM is labelled `created-by=res`, `res-name`, `res-pool`, `ttl`, `owner`. `vm rm` deletes only VMs carrying `created-by=res`; a VM registered by hand is never deleted by res
- A pool with `gpu` set is the user's permission for GPUs; there is no other switch. Removing a pool from config leaves its VMs alone but allows no new ones
- VMs are created with `block-project-ssh-keys=TRUE`, so `gcloud compute ssh` installs the caller's key in the instance's own metadata and never edits the project-wide `ssh-keys` entry (which other people's keys share, and which the `--ssh-key-expire-after` alternative rewrote on every call). The key leaves with the VM
- The instance is `res-<name>`; the name is lowercase letters, digits and `-`
- The registry entry is written after the create succeeds. `vm prune` removes entries whose VM deleted itself

## Technical layout
- no server, no database. Commands read the TOML registry, probe, then shell out
- `spec`: resource TOML, validation. `config`: `config.toml` and durations. `home`: state directory
- `endpoint`: parses `NAME:path` against the registry. `transfer`: routing, overwrite checks, hashing
- `probe`: host (TCP to the ssh port), bucket and VM (gcloud), this-machine detection
- `exec`: `Cmd`, an external command held as data so it can be printed or run, with timeouts for probes
- state lives in `~/.res`, overridable with `--home` / `RES_HOME`. `RES_HOSTNAME` overrides hostname detection
- Rust, clap derive, anyhow. Tests use PATH shims for `ssh`, `scp` and `gcloud` (`tests/support`), so nothing touches a network or a cloud account

## agent use
- stdout is data, diagnostics go to stderr, exit codes are meaningful
- `res put file` prints the URL; `res ensure vm` prints the address; `res run` returns the command's own exit code
- when something is wrong: `res show <name>`

## Not done yet
- Transports other than ssh for hosts (Rex hosts) and providers other than GCP (AWS VMs, S3 buckets)
- Host to host copies are staged through the machine running `res`
- Directory copies are not hash-verified
