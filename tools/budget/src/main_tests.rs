// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn by_default_it_settles_for_15_s_then_measures_10_s() {
    // macOS keeps finishing its start-up work for several seconds after the
    // daemon first answers (measured on CI: 32 ms of CPU in a window starting
    // 3 s in, 0 ms after 20 s). The budgets are about the steady state.
    let options = parse(args(&["famulusd"])).unwrap();
    assert_eq!(options.settle, Duration::from_secs(15));
    assert_eq!(options.window, Duration::from_secs(10));
}

#[test]
fn the_title_says_how_long_it_settled_and_measured() {
    assert_eq!(
        title("macos", Duration::from_secs(15), Duration::from_secs(10)),
        "Idle on macos: 15 s to settle, then a 10 s window"
    );
}

#[test]
fn demo_starts_the_daemon_with_demo() {
    let endpoint = Endpoint::new("/tmp/x.sock");
    let plain = parse(args(&["famulusd", "--no-tray"])).unwrap();
    let demo = parse(args(&["famulusd", "--demo", "--no-tray"])).unwrap();
    assert!(!plain.demo && demo.demo);
    let flags = |options: &Options| -> Vec<String> {
        daemon_command(options, &endpoint)
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(flags(&plain), ["--no-tray"]);
    assert_eq!(flags(&demo), ["--no-tray", "--demo"]);
    let command = daemon_command(&demo, &endpoint);
    let envs: Vec<_> = command.get_envs().collect();
    assert!(
        envs.iter().any(|(k, v)| *k == Endpoint::ENV && v.is_some()),
        "on the private endpoint: {envs:?}"
    );
}

#[test]
fn the_demo_may_not_wake_where_wakeups_are_counted() {
    let budgets = parse_budgets(include_str!("../budgets.toml")).unwrap();
    let linux = limits(&budgets, "linux", false).unwrap();
    let demo = limits(&budgets, "linux", true).unwrap();
    assert_eq!(demo.idle_wakeups, Some(0));
    assert_eq!(
        (demo.resident_kib, demo.private_kib, demo.idle_cpu_ms),
        (linux.resident_kib, linux.private_kib, linux.idle_cpu_ms),
        "the same P4 limits otherwise"
    );
    assert_ne!(
        linux.idle_wakeups,
        Some(0),
        "the plain daemon keeps its headroom"
    );
    assert_eq!(limits(&budgets, "macos", true).unwrap().idle_wakeups, None);
    assert!(limits(&budgets, "plan9", true).is_none());
}
