---
name: resource-tool
description: Use `res` whenever work involves more than one machine or a shared store - moving a file or folder to or from another computer, a shared bucket or a cloud VM, running a command on another machine, finding out which machine you are on or which machines and buckets exist, or offloading a CPU, memory, GPU or disk heavy job to a VM. Also use it when the user says "send this to the other machine", "put this in the shared bucket", or "run this somewhere bigger".
---

# Resource tool

`res` knows the user's resources: machines (hosts), buckets and VMs. Run `res --help` for the commands and `res <command> --help` for their flags. The help is the source of truth. Do not rely on a remembered command list.

## Rules

### Ask res, do not guess

Run `res whoami` to learn which machine you are on, and `res status` to see what exists and what is reachable right now. Names, addresses and buckets come from the registry. Never hardcode one from a note, a README or an old session.

`res show <name>` also reports a host's free disk space and what it can do (cpus, memory, gpu). Check it before copying something large to a machine, and before choosing where a job runs.

### Use res instead of the raw tools

For copying between resources use `res cp` and `res put`, not `scp`, `rsync`, `gcloud storage cp` or `rex cp`. For running something elsewhere use `res run`, not `ssh`, `rex -S` or `gcloud compute ssh`. For VMs use `res vm`, not `gcloud compute instances create`. `res` picks the transport, refuses to overwrite, checks hashes and applies the cost guardrails. The raw tools skip all of that.

### Data files go to the shared bucket

A file the user will want later (a result, an export, a plot, a dataset) belongs in the bucket, not only on this machine. Upload with `res put <file>` and tell the user the `gs://` URL it prints. It lands under `<project>/<date>/`. Do not upload secrets, credentials, `.env` files, keys or anything the user has not asked you to share.

### A sleeping host is not an error to retry

`res check <name>` and `res ensure <name>` say whether a host answers. If it does not, stop. Do not loop. Use `res put` so the file waits in the bucket, and tell the user which host to fetch it on.

### Offload heavy work, then clean up

If a task needs more CPU, memory, GPU or disk than this machine has (`res show <name>` lists what each registered machine can do), a VM may be the right place. VM shapes come from the pools in the user's `~/.res/config.toml`; you pick a pool, you cannot change its machine type, disk or GPU. Unless the user's standing instructions say you may create VMs yourself, propose it first: the pool, the `--ttl`, and why. Then:

```bash
res vm create <name> --pool <pool> --ttl 2h --dry-run   # show the command
res vm create <name> --pool <pool> --ttl 2h
res ensure <name>                                               # waits until ssh works
res cp ./job <name>:work/ -r
res run <name> -- <command>
res cp <name>:work/results.csv ./
res put results.csv                                             # keep the result in the bucket
res vm rm <name>                                                # delete it when the job is done
```

Every VM deletes itself at its ttl anyway, but delete it as soon as you are done. Pick the shortest ttl that fits. `res vm ls` shows every VM res created, including ones another machine made, and how full each pool is. If a pool is full, do not work around it: wait, free a slot you own with `res vm rm`, or ask the user. GPU VMs exist only in pools the user gave a `gpu`; never create one without the user's explicit yes.

### Registering and removing resources needs the user

`res add` and `res remove` change the registry. Suggest them, do not run them unless the user agrees. They never touch the resource itself.

### Read before guessing

When something fails, run `res show <name>` first. It prints the spec, a live probe and how the resource is reached. A failed transfer leaves the destination as it was, and `--dry-run` on `cp`, `put`, `run` and `vm` prints the exact commands without running them.

### When res cannot do what you need, file an issue

If you try to do something with resources and `res` cannot do it (a missing command or flag, a resource kind or transport it does not support, a wrong or confusing result, a guardrail that blocks legitimate work), open an issue instead of silently working around it:

```bash
gh issue create --repo jcooper036/resource-tool --title "<what you could not do>" --body "<what you tried, the command, the output, what you expected>"
```

The repository is public. Describe the problem generically: no real machine names, addresses, bucket names, project ids, file contents or paths from the user's setup. Say that you filed it. Finishing the user's task with the raw tool afterwards is fine when they need the result now; tell them you did.

### Do not touch the state directory

Never edit `~/.res` by hand to work around an error, and never delete a VM with raw `gcloud`. Use `res remove`, `res vm rm` and `res vm prune`.

## Reading output

Stdout is data and diagnostics go to stderr. `res cp` and `res put` print where the data landed. `res ensure` prints the address. `res run` passes the remote command's own exit code through. Commands that report state take `--json`.

## Addressing

`NAME:path` is a path on a registered resource, `gs://...` is a bucket URL, anything else is a local path. A path on a host or VM that is not absolute is relative to the login home. A bucket name is a prefix: `shared:reports/a.csv` is `gs://<that bucket>/reports/a.csv`. A trailing `/` on the destination means "into that folder". A local path containing a colon must start with `./`.

## Example workflows

### Send a file to the other machine

```bash
res whoami
res status
res cp ./report.pdf <other-machine>:Downloads/
```

### Share a result so every machine can reach it

```bash
URL=$(res put results.csv)
echo "uploaded to $URL"
```

### Fetch from the bucket

```bash
res cp shared:project/2026-01-31/results.csv ./
```

### Run a command on another machine

```bash
res run <other-machine> -- uname -a
```
