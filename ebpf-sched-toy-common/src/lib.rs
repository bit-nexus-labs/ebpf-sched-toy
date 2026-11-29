#![no_std]

#[cfg(any(feature = "user", test))]
extern crate alloc;

#[cfg(test)]
extern crate std;

#[cfg(any(feature = "user", test))]
use alloc::{format, string::String, vec::Vec};

pub const PREV_PID_OFFSET: usize = 24;
pub const PREV_PID_SIZE: usize = 4;
pub const MAX_ENTRIES: u32 = 10240;
pub const COMM_LEN: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwitchStat {
    pub switches: u64,
    pub comm: [u8; COMM_LEN],
}

#[cfg(feature = "user")]
unsafe impl aya::Pod for SwitchStat {}

pub fn comm_bytes_to_str(comm: &[u8; COMM_LEN]) -> &str {
    let len = comm.iter().position(|&b| b == 0).unwrap_or(COMM_LEN);
    core::str::from_utf8(&comm[..len]).unwrap_or("<invalid>")
}

#[cfg(any(feature = "user", test))]
pub fn sum_switches_by_comm(entries: &[(u32, SwitchStat)], target_comm: &str) -> u64 {
    let mut sum: u64 = 0;
    for (_pid, stat) in entries {
        if comm_bytes_to_str(&stat.comm) == target_comm {
            sum = sum.saturating_add(stat.switches);
        }
    }
    sum
}

#[cfg(any(feature = "user", test))]
pub fn select_top_k(mut entries: Vec<(u32, SwitchStat)>, k: usize) -> Vec<(u32, SwitchStat)> {
    entries.sort_by(|a, b| b.1.switches.cmp(&a.1.switches).then_with(|| a.0.cmp(&b.0)));
    entries.truncate(k);
    entries
}

#[cfg(any(feature = "user", test))]
pub fn format_comm_line(target_comm: &str, switches: u64) -> String {
    format!("COMM {} switches={}", target_comm, switches)
}

#[cfg(any(feature = "user", test))]
pub fn format_top_entry(rank: usize, pid: u32, comm: &str, switches: u64) -> String {
    format!(
        "#{:<2} PID: {:<6} | COMM: {:<16} | SWITCHES: {}",
        rank, pid, comm, switches
    )
}

#[cfg(test)]
mod tests {
    use std::vec;

    use super::*;

    fn make_stat(switches: u64, comm_str: &str) -> SwitchStat {
        let mut comm = [0u8; COMM_LEN];
        let bytes = comm_str.as_bytes();
        let len = bytes.len().min(COMM_LEN);
        comm[..len].copy_from_slice(&bytes[..len]);
        SwitchStat { switches, comm }
    }

    #[test]
    fn test_comm_bytes_to_str() {
        let stat = make_stat(10, "svm_sleeper");
        assert_eq!(comm_bytes_to_str(&stat.comm), "svm_sleeper");

        let full = [b'a'; COMM_LEN];
        assert_eq!(comm_bytes_to_str(&full), "aaaaaaaaaaaaaaaa");

        let empty = [0u8; COMM_LEN];
        assert_eq!(comm_bytes_to_str(&empty), "");
    }

    #[test]
    fn test_sum_switches_by_comm_single_and_multiple() {
        let entries = [
            (100, make_stat(500, "svm_sleeper")),
            (200, make_stat(700, "svm_sleeper")),
            (300, make_stat(1000, "swapper/0")),
        ];
        assert_eq!(sum_switches_by_comm(&entries, "svm_sleeper"), 1200);
        assert_eq!(sum_switches_by_comm(&entries, "swapper/0"), 1000);
        assert_eq!(sum_switches_by_comm(&entries, "nonexistent"), 0);
    }

    #[test]
    fn test_sum_switches_by_comm_empty_entries() {
        let entries: [(u32, SwitchStat); 0] = [];
        assert_eq!(sum_switches_by_comm(&entries, "svm_sleeper"), 0);
    }

    #[test]
    fn test_select_top_k_orders_descending_and_ties() {
        let entries = vec![
            (20, make_stat(100, "proc_b")),
            (10, make_stat(100, "proc_a")),
            (30, make_stat(500, "proc_c")),
            (40, make_stat(50, "proc_d")),
        ];
        let top = select_top_k(entries, 2);
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].0, 30);
        assert_eq!(top[0].1.switches, 500);
        // Tie break by PID ascending: 10 comes before 20
        assert_eq!(top[1].0, 10);
        assert_eq!(top[1].1.switches, 100);
    }

    #[test]
    fn test_select_top_k_zero_and_large() {
        let entries = vec![(1, make_stat(10, "p1"))];
        assert_eq!(select_top_k(entries.clone(), 0).len(), 0);
        assert_eq!(select_top_k(entries, 10).len(), 1);
    }

    #[test]
    fn test_formatting_functions() {
        assert_eq!(
            format_comm_line("svm_sleeper", 1500),
            "COMM svm_sleeper switches=1500"
        );
        let top_line = format_top_entry(1, 1234, "svm_sleeper", 1500);
        assert!(top_line.contains("#1 "));
        assert!(top_line.contains("PID: 1234"));
        assert!(top_line.contains("COMM: svm_sleeper"));
        assert!(top_line.contains("SWITCHES: 1500"));
    }
}
