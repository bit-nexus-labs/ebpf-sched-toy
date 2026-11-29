#![no_std]
#![no_main]

use aya_ebpf::{
    helpers::bpf_get_current_comm,
    macros::{map, tracepoint},
    maps::PerCpuHashMap,
    programs::TracePointContext,
};
use ebpf_sched_toy_common::{COMM_LEN, MAX_ENTRIES, PREV_PID_OFFSET, SwitchStat};

#[map]
static SWITCH_COUNTS: PerCpuHashMap<u32, SwitchStat> =
    PerCpuHashMap::with_max_entries(MAX_ENTRIES, 0);

#[tracepoint]
pub fn ebpf_sched_toy(ctx: TracePointContext) -> u32 {
    try_ebpf_sched_toy(ctx).unwrap_or_default()
}

fn try_ebpf_sched_toy(ctx: TracePointContext) -> Result<u32, i32> {
    let prev_pid: u32 = unsafe { ctx.read_at(PREV_PID_OFFSET)? };
    let comm: [u8; COMM_LEN] = bpf_get_current_comm().unwrap_or_default();

    if let Some(stat) = SWITCH_COUNTS.get_ptr_mut(prev_pid) {
        unsafe {
            (*stat).switches += 1;
            (*stat).comm = comm;
        }
    } else {
        let initial = SwitchStat { switches: 1, comm };
        let _ = SWITCH_COUNTS.insert(prev_pid, initial, 0);
    }

    Ok(0)
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[unsafe(link_section = "license")]
#[unsafe(no_mangle)]
static LICENSE: [u8; 13] = *b"Dual MIT/GPL\0";
