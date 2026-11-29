use std::{thread::sleep, time::Duration};

use anyhow::Context as _;
use aya::{maps::PerCpuHashMap, programs::TracePoint};
use clap::Parser;
use ebpf_sched_toy_common::{
    COMM_LEN, PREV_PID_OFFSET, PREV_PID_SIZE, SwitchStat, comm_bytes_to_str, format_comm_line,
    format_top_entry, select_top_k, sum_switches_by_comm,
};

#[derive(Debug, Parser)]
struct Opt {
    #[clap(short, long, default_value_t = 5)]
    seconds: u64,

    #[clap(short, long)]
    comm: Option<String>,

    #[clap(short, long, default_value_t = 5)]
    top: usize,
}

fn bump_memlock_rlimit() {
    let rlim = libc::rlimit {
        rlim_cur: libc::RLIM_INFINITY,
        rlim_max: libc::RLIM_INFINITY,
    };
    // Modern kernels (5.11+) use memcg-based accounting for BPF maps; RLIMIT_MEMLOCK
    // failure is safely ignored here for backward compatibility with older kernels.
    let _ = unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &rlim) };
}

fn parse_field_attr(line: &str, key: &str) -> Option<usize> {
    let start = line.find(key)? + key.len();
    let rest = &line[start..];
    let end = rest.find(';')?;
    rest[..end].trim().parse().ok()
}

fn verify_tracepoint_layout() -> anyhow::Result<()> {
    const PATH: &str = "/sys/kernel/tracing/events/sched/sched_switch/format";
    const ALT_PATH: &str = "/sys/kernel/debug/tracing/events/sched/sched_switch/format";

    let content = std::fs::read_to_string(PATH)
        .or_else(|_| std::fs::read_to_string(ALT_PATH))
        .with_context(|| format!("unable to read sched_switch format from {PATH} or {ALT_PATH}"))?;

    for line in content.lines() {
        if line.contains("prev_pid") {
            let offset = parse_field_attr(line, "offset:")
                .context("missing offset in prev_pid format field")?;
            let size =
                parse_field_attr(line, "size:").context("missing size in prev_pid format field")?;

            if offset != PREV_PID_OFFSET || size != PREV_PID_SIZE {
                anyhow::bail!(
                    "Kernel sched_switch layout mismatch: expected offset={}, size={}, got offset={}, size={}",
                    PREV_PID_OFFSET,
                    PREV_PID_SIZE,
                    offset,
                    size
                );
            }
            return Ok(());
        }
    }
    anyhow::bail!("prev_pid field not found in tracepoint format file")
}

fn read_all_stats(
    switch_counts: &PerCpuHashMap<&aya::maps::MapData, u32, SwitchStat>,
) -> anyhow::Result<Vec<(u32, SwitchStat)>> {
    let mut entries = Vec::new();
    for item in switch_counts.iter() {
        let (pid, per_cpu_values) = item?;
        let total_switches: u64 = per_cpu_values.iter().map(|s| s.switches).sum();
        let mut comm = [0u8; COMM_LEN];
        for s in per_cpu_values.iter() {
            if s.comm[0] != 0 {
                comm = s.comm;
                break;
            }
        }
        entries.push((
            pid,
            SwitchStat {
                switches: total_switches,
                comm,
            },
        ));
    }
    Ok(entries)
}

fn report_top_k(entries: &[(u32, SwitchStat)], k: usize) {
    let top_entries = select_top_k(entries.to_vec(), k);
    println!(
        "--- Top {} Processes by Context Switches ---",
        top_entries.len()
    );
    for (i, (pid, stat)) in top_entries.iter().enumerate() {
        let comm_str = comm_bytes_to_str(&stat.comm);
        println!("{}", format_top_entry(i + 1, *pid, comm_str, stat.switches));
    }
}

fn attach_tracepoint(ebpf: &mut aya::Ebpf) -> anyhow::Result<()> {
    let program: &mut TracePoint = ebpf
        .program_mut("ebpf_sched_toy")
        .context("program ebpf_sched_toy not found")?
        .try_into()?;
    program.load()?;
    program
        .attach("sched", "sched_switch")
        .context("failed to attach tracepoint sched:sched_switch")?;
    Ok(())
}

fn sample_and_report(
    switch_counts: &PerCpuHashMap<&aya::maps::MapData, u32, SwitchStat>,
    seconds: u64,
) -> anyhow::Result<()> {
    for sec in 1..=seconds {
        sleep(Duration::from_secs(1));
        let stats = read_all_stats(switch_counts)?;
        let total_switches: u64 = stats.iter().map(|s| s.1.switches).sum();
        println!(
            "[progress] t={}s: {} PIDs tracked, {} total switches recorded",
            sec,
            stats.len(),
            total_switches
        );
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let opt = Opt::parse();
    bump_memlock_rlimit();
    verify_tracepoint_layout()?;

    let mut ebpf = aya::Ebpf::load(aya::include_bytes_aligned!(concat!(
        env!("OUT_DIR"),
        "/ebpf-sched-toy"
    )))?;

    attach_tracepoint(&mut ebpf)?;
    println!(
        "Attached tracepoint sched:sched_switch, sampling for {}s...",
        opt.seconds
    );

    let map = ebpf
        .map("SWITCH_COUNTS")
        .context("SWITCH_COUNTS map not found")?;
    let switch_counts: PerCpuHashMap<_, u32, SwitchStat> = PerCpuHashMap::try_from(map)?;

    sample_and_report(&switch_counts, opt.seconds)?;

    let final_stats = read_all_stats(&switch_counts)?;
    report_top_k(&final_stats, opt.top);

    if let Some(target_comm) = opt.comm {
        let switches = sum_switches_by_comm(&final_stats, &target_comm);
        println!("{}", format_comm_line(&target_comm, switches));
    }

    Ok(())
}
