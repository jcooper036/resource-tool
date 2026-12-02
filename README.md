# Resource Tool

`res` is for working across more than one machine. It knows your laptop, your desktop, your cloud buckets and your cloud VMs as named **resources**, so you and your agents can ask "which machine am I, what else is there, is it up?", move a file between any two of them, run a command on one, or spin up a short-lived VM for a heavy job, without remembering a single address or flag.

```bash
res whoami                              # which registered machine is this?
res status                              # what exists, and what answers right now
res cp ./report.pdf my-laptop:Downloads/
res put results.csv                     # -> gs://<shared bucket>/<project>/<date>/results.csv
res run my-desktop -- uname -a
res vm create crunch --ttl 2h           # a VM from your only pool, deleting itself in 2 hours
```

It does not reimplement ssh, scp or gcloud. It is a router over them: a registry, one naming scheme, safety checks (no silent overwrites, hash verification, a fast failure for a sleeping machine, VM cost limits) and a stable interface that is easy for an agent to use correctly.

## Install

```bash
git clone git@github.com:jcooper036/resource-tool.git
cd resource-tool
cargo install --path .
```

If you haven't used cargo before, add this to your shell profile (`.bashrc`, `.zshrc`):
```bash
export PATH="$HOME/.cargo/bin:$PATH"
```
`res` installs to `~/.cargo/bin`. Run `res --help` for the commands; every subcommand has its own `--help`. Hosts are reached with `ssh`/`scp`, buckets and VMs with `gcloud`, so install and sign in to whichever you use.

### Installing for agents
Link the skill into your agent's skills folder so every agent learns the tool:
```bash
ln -s ~/<path-to-resource-tool>/.agents/skills/resource-tool ~/<path-to-agent-config>/skills/resource-tool
```
That way you pick up skill updates with `res update`.

### Updating
```bash
res update
```
This pulls from the remote and reinstalls at the same place as your checkout.

## Setting up your registry

`res` keeps what it knows about *your* machines in `~/.res` (override with `--home` or `RES_HOME`). That directory is yours and is never part of this repository. Nothing in this repo names a real machine, bucket or project.

```bash
# Machines. --hostname is a name the machine calls itself (scutil --get LocalHostName, hostname).
res add my-laptop  --kind host --address my-laptop  --user me --hostname Example-Laptop
res add my-desktop --kind host --address my-desktop --user me --hostname Example-Desktop

# A shared bucket that `res put` uses by default
res add shared --kind bucket --uri gs://example-shared-bucket --default
```

`res add` writes one TOML file per resource into `~/.res/resources/`. You can also write them by hand; see [`examples/`](examples). Because machines are matched by `--hostname`, the **same registry works on every machine**: copy `~/.res/resources/` to each one (for example with `res cp`) and `res whoami` answers differently on each.

VM settings (project, zone, size, cost limits) go in `~/.res/config.toml`; see [`examples/config.toml`](examples/config.toml).

## Concepts

### A resource is a named thing work can live on
Three kinds:

| Kind | What it is | Reached with |
|---|---|---|
| `host` | a machine you can ssh to (laptop, desktop, server) | `ssh`, `scp` |
| `bucket` | a `gs://` bucket | `gcloud storage` |
| `vm` | a cloud VM | `gcloud compute` |

Each can carry what it can do (`cpus`, `memory_gb`, `disk_gb`, `gpu`), so work can be placed on the right one.

### Paths say which resource they are on
`NAME:path` is a path on a registered resource, `gs://...` is a bucket URL, and anything else is local. A bucket name is a prefix: `shared:reports/a.csv` is `gs://example-shared-bucket/reports/a.csv`. A destination ending in `/` means "into that folder". A local path that contains a colon must start with `./`. A path on a host or VM that is not absolute is relative to the login home.

### The machine you are on is just a local path
`res whoami` finds the host whose `hostnames` match this machine. A path on that host is local, so `my-laptop:notes.txt` on the laptop is simply `notes.txt`. This is what lets the same commands, and the same registry, work from either machine.

### Nothing is overwritten silently
`res cp` checks the final destination first and refuses unless you pass `--force`. After a single-file copy it compares sha256 on both ends when both can compute one. A bucket cannot, and gcloud validates its own transfers.

### A sleeping machine fails fast
Hosts get a TCP check on their ssh port first. A laptop that is asleep produces an error in about three seconds that points at `res put`, instead of an ssh timeout. Put the file in the shared bucket and fetch it when the machine is back.

### VMs are short-lived and cost-limited
`res vm create` takes a pool from your config (`--pool`, optional when you define just one) and requires `--ttl`, capped by that pool's `max_ttl`. A pool says what may exist: `max` VMs of one machine type, disk, spot setting and optional GPU, so the config describes kinds of VMs rather than instances (see `examples/config.toml`). `create` refuses when the pool already has `max` VMs; self-deleted and preempted VMs free their slot. The VM carries `--max-run-duration` and `--instance-termination-action=DELETE`, so it deletes itself even if everyone forgets it. It is labelled `created-by=res`, and GPUs exist only in pools you give a `gpu`. `res vm rm` only deletes VMs res created.

## Commands

| Command | |
|---|---|
| `whoami` | name of the registered host this machine is |
| `registry` | list registered resources (no network) |
| `status` (`ls`) | probe every resource: `self`, `up`, `down`, `stopped`, `missing`, `error` |
| `show <name>` | spec, live probe, how it is reached, a host's free disk space |
| `check <name>` | exit 0 only if usable right now |
| `ensure <name>` | host: wait briefly. VM: start it and wait for ssh. Prints the address |
| `run <name> -- <cmd>` | run a command there; its exit code passes through |
| `cp <src> <dst>` | copy between this machine, hosts, VMs and buckets (`-r`, `-f`, `--dry-run`) |
| `put <file>...` | upload to `<bucket>/<project>/<date>/` and print the URLs |
| `add` / `remove` | edit the registry (never touches the resource) |
| `vm create\|ls\|rm\|prune` | short-lived VMs |
| `update` | rebuild and reinstall from source |

`--dry-run` on `cp`, `put`, `run` and `vm create|rm` prints the exact `ssh`, `scp` and `gcloud` commands without running them.

## Output for scripts and agents

Stdout is data, diagnostics go to stderr, and exit codes are meaningful. Commands that report state take `--json`. `res put` prints the URL, `res ensure` prints the address, and `res run` exits with the remote command's own status.

## Security

- `res` runs `ssh`, `scp` and `gcloud` as you. An agent with `res` can read and write anything you can reach on every registered resource. Register only resources you are willing to give to it.
- A registry entry is trusted: its `address`, `user` and `instance` end up on command lines. Only add entries you have read.
- Files in a shared bucket are readable by everyone with access to that bucket. Never `res put` secrets.
- VMs cost money. The pool sizes, ttl caps, spot default and the GPU pools limit the damage, but a pool you size too large is still money.
- `res` does not authenticate anything itself; it relies on your ssh keys and gcloud login.

Provided as is, without warranty. See LICENSE.

## Development

```bash
cargo test
```

Tests put fake `ssh`, `scp` and `gcloud` programs first on `PATH`, so the suite needs no network, no cloud account and no other machine. Design notes are in `AGENTS.md`.
