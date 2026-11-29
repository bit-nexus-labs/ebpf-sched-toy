# ebpf-sched-toy

An eBPF scheduler monitor built with Aya in Rust. Attaches to the Linux `sched:sched_switch` kernel tracepoint to count per-PID context switch events and aggregates processes via an in-kernel per-CPU BPF hash map with command names.

---

## What It Does

- Attaches an eBPF tracepoint program to `sched:sched_switch`.
- On every thread switch, extracts the switched-out process identifier (`prev_pid`) from the tracepoint context and reads the command name directly from the task via `bpf_get_current_comm()`.
- Records context switch counts and command names in a `PerCpuHashMap<u32, SwitchStat>` to prevent CPU contention and lost increments across cores (e.g. concurrent switches of the idle thread).
- Userspace loader reads the BPF map once per second (the entries are not removed; counts are cumulative).
- At completion, sorts and displays the top-k processes with command names retrieved directly from kernel memory.
- When `--comm <name>` is provided, sums switches across all entries sharing that exact command name and outputs `COMM <name> switches=<n>`. If no entry matches, it outputs `COMM <name> switches=0`.

---

## Prerequisites

This project is intended to run from a clean Linux machine with one command. It was tested on a single machine running WSL2 Ubuntu 24.04 with Linux kernel 6.18.58.1-microsoft-standard-WSL2.

Requirements:
- Linux kernel with tracepoint and BPF support (`CONFIG_BPF_EVENTS`, `CONFIG_PERF_EVENTS`, `CONFIG_DEBUG_INFO_BTF`).
- Passwordless `sudo` (e.g. `sudo -n true` succeeds) for attaching tracepoints and loading BPF programs.
- Standard tools: `python3`.
- Rust toolchain: `rustup` with the nightly toolchain and `rust-src` component:
  ```bash
  rustup toolchain install nightly --component rust-src
  ```
- eBPF linker: `bpf-linker`:
  ```bash
  cargo install cargo-binstall
  cargo binstall bpf-linker
  # Alternatively, build from source: cargo install bpf-linker
  ```
- Note on `clang`/LLVM: Testing on this machine confirmed that `clang` is **not required** (neither `clang` nor `clang++` is installed; Aya compiles via rustc's `bpfel` target and links with `bpf-linker`).

---

## How to Run It with One Command

Run the end-to-end automated demonstration script from the repository root:

```bash
./scripts/demo.sh
```

The script:
1. Compiles both userspace and eBPF crates (`cargo build`).
2. Launches an active sleep workload in the background with a designated kernel command name `svm_sleeper` via `prctl`:
   ```python
   python3 -c "import ctypes,time; ctypes.CDLL(None).prctl(15, b'svm_sleeper', 0, 0, 0); [time.sleep(0.001) for _ in range(2000)]"
   ```
3. Invokes the loader with tracepoint sampling for 5 seconds targeting `--comm svm_sleeper`.
4. Asserts that `COMM svm_sleeper switches=<n>` records at least 1,000 context switches and that the top-k list is printed.
5. Prints `PASS` upon assertion success.

---

## What I Observed

Real output from an execution run:

```text
--- Starting sleep workload in background with comm 'svm_sleeper' ---
Workload running with PID 231163 and comm 'svm_sleeper'
--- Running loader with tracepoint sampling ---
Attached tracepoint sched:sched_switch, sampling for 5s...
[progress] t=1s: 38 PIDs tracked, 1887 total switches recorded
[progress] t=2s: 41 PIDs tracked, 3726 total switches recorded
[progress] t=3s: 49 PIDs tracked, 3984 total switches recorded
[progress] t=4s: 49 PIDs tracked, 4054 total switches recorded
[progress] t=5s: 50 PIDs tracked, 4173 total switches recorded
--- Top 5 Processes by Context Switches ---
#1  PID: 0      | COMM: swapper/0        | SWITCHES: 2081
#2  PID: 6241   | COMM: svm_sleeper      | SWITCHES: 1793
#3  PID: 5356   | COMM: kworker/u32:2    | SWITCHES: 75
#4  PID: 16     | COMM: rcu_preempt      | SWITCHES: 35
#5  PID: 124    | COMM: chronyd          | SWITCHES: 20
COMM svm_sleeper switches=1793
--- Verifying assertions ---
ok: workload comm 'svm_sleeper' recorded 1793 switches (>= 1000 threshold)
ok: top-k processes reported successfully
PASS
```

### Key Observations:
1. **Kernel Idle Thread (`swapper/0`)**: PID 0 displays the kernel idle task name `swapper/0`. Multi-core CPUs constantly enter and leave idle states, accounting for >2,000 switches in 5 seconds.
2. **Workload Signature**: The designated process `svm_sleeper` recorded 1,793 context switches in ~2.5 seconds, distinctly identified by name without PID guessing.
3. **PID Namespace Divergence**: The userspace Python process reported PID `231163` via `os.getpid()`, while the kernel tracepoint recorded root-namespace PID `6241`. Matching by kernel command name (`comm`) from the BPF map provides verifiable process correlation regardless of container or namespace virtualization.

---

## How It Works

### File Structure
- `Cargo.lock`: Pinned workspace dependencies.
- `ebpf-sched-toy/src/main.rs`: Userspace loader, tracepoint verification, periodic progress reporting loop, CLI parser.
- `ebpf-sched-toy-ebpf/src/main.rs`: In-kernel eBPF tracepoint handler.
- `ebpf-sched-toy-common/src/lib.rs`: Layout constants, shared `SwitchStat` struct, pure comm-sum and top-k selection logic with host unit tests.
- `scripts/demo.sh`: Self-contained end-to-end verification and test harness.

### Where the Data Comes From
When the Linux kernel performs a context switch, it invokes `sched:sched_switch` defined in `include/trace/events/sched.h`. The kernel layout exposed at `/sys/kernel/tracing/events/sched/sched_switch/format` provides:

```text
offset: 0;  size: 2;  common_type
offset: 4;  size: 4;  common_pid
offset: 8;  size: 16; prev_comm
offset: 24; size: 4;  prev_pid
offset: 28; size: 4;  prev_prio
offset: 32; size: 8;  prev_state
offset: 40; size: 16; next_comm
offset: 56; size: 4;  next_pid
```

The eBPF program reads `prev_pid` at offset 24 via `ctx.read_at(24)` and captures the current task comm via `bpf_get_current_comm()`.

### Why PerCpuHashMap
Using a standard hash map with non-atomic increments loses counts when multiple CPU cores switch out the idle task (PID 0) simultaneously. `PerCpuHashMap` allocates per-CPU memory slots for each entry, eliminating lock contention and race conditions in the kernel. Userspace aggregates the per-CPU counts when reading the map.

---

## What I Would Do With It

I would extend the program to also read `next_pid` and a timestamp from the same tracepoint, so that it can measure how long a process waits before it runs again (scheduling latency), not only how often it is switched out. After that I would point it at a real process, for example the Agave test validator, to see which of its threads are switched most often. I have not done either of these yet; both are plans, not results.

---

## Limits

1. **Namespace Virtualization (WSL2 / Containers)**:
   - The tracepoint records root-namespace PIDs (`init_pid_ns`). PIDs displayed by the loader represent the kernel root view and may differ from container virtual PIDs shown in `ps`.
2. **Tracepoint Overhead**:
   - `sched:sched_switch` fires on every scheduling event across all CPUs. High-frequency tracing in heavy production environments incurs measurable CPU overhead.
3. **Single-Machine Testing**:
   - This program has only been verified on the test machine described under Prerequisites.

---

## Open Questions

- **In-Kernel PID Namespace Resolution**:
   - Evaluating `bpf_get_ns_current_pid_tgid` with tracepoint contexts to map namespace-specific PIDs directly inside the kernel handler when container-specific PID filtering is required.

---

## How this was made

I did not type this code myself. I chose the assignment (week 4 of the SVM Engineering course) and the design goals; a coding agent running on Gemini in Antigravity wrote the Rust code and the scripts; Claude (by Anthropic) wrote the task description and reviewed the results. Review found real mistakes that were fixed before publishing, for example the first version of the process check in `ebpf-sched-toy` used a heuristic that could not prove which process was measured, and it was replaced by matching the kernel command name. The demo scripts were run on my own machine (WSL2); the outputs in this README are from those runs. I will explain the design and the results in the review.
