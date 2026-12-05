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
