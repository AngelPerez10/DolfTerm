use dolf_render::LogoId;

use super::summary::summarize;
use super::*;

fn data() -> UsageData {
    UsageData {
        agents: vec![
            ("a0".to_owned(), LogoId::Claude),
            ("a1".to_owned(), LogoId::OpenAi),
        ],
        models: vec![
            ("model-a".to_owned(), Provider::Anthropic),
            ("model-b".to_owned(), Provider::OpenAi),
        ],
        records: Vec::new(),
        limits: Vec::new(),
    }
}

fn rec(days_ago: u16, agent: usize, model: usize, input: u64) -> UsageRecord {
    UsageRecord {
        days_ago,
        weekday: 2,
        hour: 10,
        agent,
        model,
        input,
        cached_input: 0,
        output: input / 2,
        turns: 1,
        tasks: 1,
        ms: 60_000,
        cost_nano: input.saturating_mul(3),
        unpriced: 0,
    }
}

#[test]
fn summary_of_empty_data_is_all_zero_and_no_deltas() {
    for range in [Range::Days7, Range::Days30, Range::Days90, Range::All] {
        let s = summarize(&UsageData::default(), range, None);
        for k in [&s.input, &s.output, &s.cost, &s.tasks, &s.agent_ms] {
            assert_eq!(k.value, 0);
            assert_eq!(k.delta_pct, None);
        }
        assert!(s.models.is_empty() && s.agents.is_empty());
        assert_eq!(s.busiest, None);
        assert_eq!(s.days_active, 0);
        assert_eq!(s.per_day_avg, 0);
        assert_eq!(s.cache_pct, 0);
        assert_eq!(s.output_per_turn_x10, 0);
        assert_eq!(s.max_concurrent, 0);
        assert!(s.heat.iter().flatten().all(|&v| v == 0));
    }
}

#[test]
fn range_filters_records() {
    let mut d = data();
    d.records = vec![rec(3, 0, 0, 10), rec(10, 0, 0, 10), rec(40, 0, 0, 10)];
    let n = |r| summarize(&d, r, None).tasks.value;
    assert_eq!(n(Range::Days7), 1);
    assert_eq!(n(Range::Days30), 2);
    assert_eq!(n(Range::Days90), 3);
    assert_eq!(n(Range::All), 3);
    assert_eq!(Range::Days7.days(), Some(7));
    assert_eq!(Range::All.days(), None);
}

#[test]
fn delta_compares_with_the_previous_period() {
    let mut d = data();
    d.records = vec![rec(2, 0, 0, 100), rec(9, 0, 0, 50)];
    let s = summarize(&d, Range::Days7, None);
    assert_eq!(s.input.value, 100);
    assert_eq!(s.input.delta_pct, Some(100));
    assert_eq!(summarize(&d, Range::All, None).input.delta_pct, None);
    // Nothing in the previous period: no delta.
    d.records = vec![rec(2, 0, 0, 100)];
    assert_eq!(summarize(&d, Range::Days7, None).input.delta_pct, None);
    // A drop.
    d.records = vec![rec(2, 0, 0, 50), rec(9, 0, 0, 100)];
    assert_eq!(summarize(&d, Range::Days7, None).input.delta_pct, Some(-50));
}

#[test]
fn agent_filter_restricts_every_block() {
    let mut d = data();
    let mut r0 = rec(1, 0, 0, 100);
    r0.hour = 8;
    let mut r1 = rec(1, 1, 1, 30);
    r1.hour = 15;
    d.records = vec![r0, r1];
    let s = summarize(&d, Range::Days7, Some(1));
    assert_eq!(s.input.value, 30);
    assert_eq!(s.tasks.value, 1);
    assert_eq!(s.by_day.iter().map(|b| b.0).sum::<u64>(), 30);
    assert_eq!(s.heat[2][8], 0);
    assert_eq!(s.heat[2][15], 45);
    assert_eq!(s.busiest, Some((2, 15)));
    assert_eq!(s.models.len(), 1);
    assert_eq!(s.models[0].id, 1);
    assert_eq!(s.agents.len(), 1);
    assert_eq!(s.max_concurrent, 1);
    let all = summarize(&d, Range::Days7, None);
    assert_eq!(all.models.len(), 2);
    assert_eq!(all.models[0].id, 0, "sorted by input, descending");
    assert_eq!(all.agents[0].id, 0);
}

#[test]
fn cache_share_and_per_turn() {
    let mut d = data();
    let mut r = rec(0, 0, 0, 1000);
    r.cached_input = 980;
    r.output = 2290;
    r.turns = 100;
    d.records = vec![r];
    let s = summarize(&d, Range::Days7, None);
    assert_eq!(s.cache_pct, 98);
    assert_eq!(s.output_per_turn_x10, 229);
    assert_eq!(s.turns, 100);
}

#[test]
fn up_to_n_at_once_counts_distinct_agents_in_one_hour_of_one_day() {
    let mut d = data();
    d.records = vec![
        rec(1, 0, 0, 1),
        rec(1, 1, 0, 1),
        rec(1, 1, 1, 1),
        rec(2, 0, 0, 1),
    ];
    assert_eq!(summarize(&d, Range::Days7, None).max_concurrent, 2);
    let mut other_hour = rec(1, 1, 0, 1);
    other_hour.hour = 11;
    d.records = vec![rec(1, 0, 0, 1), other_hour];
    assert_eq!(summarize(&d, Range::Days7, None).max_concurrent, 1);
}

#[test]
fn mini_bars_cover_the_range_and_group_above_30() {
    let mut d = data();
    d.records = vec![rec(0, 0, 0, 7), rec(6, 0, 0, 3)];
    let s = summarize(&d, Range::Days7, None);
    assert_eq!(s.by_day.len(), 7);
    assert_eq!(s.mini[0].len(), 7);
    assert_eq!(s.mini[0][6], 7, "newest day is the last bar");
    assert_eq!(s.mini[0][0], 3);
    assert_eq!(s.days_active, 2);
    // Tokens (input + output) over the two active days: (7 + 3 + 3 + 1) / 2.
    assert_eq!(s.per_day_avg, 7);
    d.records = (0..90).map(|i| rec(i, 0, 0, 1)).collect();
    let s = summarize(&d, Range::Days90, None);
    assert_eq!(s.by_day.len(), 90);
    assert_eq!(s.mini[0].len(), 30);
    assert!(s.mini[0].iter().all(|&v| v == 3));
    assert_eq!(s.mini[2].iter().sum::<u64>(), 270);
    assert_eq!(s.mini[3].iter().sum::<u64>(), 90);
    d.records = vec![rec(100, 0, 0, 5)];
    let s = summarize(&d, Range::All, None);
    assert_eq!(s.by_day.len(), 101);
    assert!(s.mini[0].len() <= 30);
    assert_eq!(s.mini[0].iter().sum::<u64>(), 5);
}

#[test]
fn providers_are_per_mille_of_tokens() {
    let mut d = data();
    let mut a = rec(0, 0, 0, 300);
    a.output = 0;
    let mut b = rec(0, 0, 1, 100);
    b.output = 0;
    d.records = vec![a, b];
    let s = summarize(&d, Range::Days7, None);
    let get = |p| s.providers.iter().find(|x| x.0 == p).map(|x| x.1);
    assert_eq!(get(Provider::Anthropic), Some(750));
    assert_eq!(get(Provider::OpenAi), Some(250));
    assert_eq!(get(Provider::Google), Some(0));
}

#[test]
fn cost_is_added_up_and_missing_prices_are_told() {
    let mut d = data();
    let mut unknown = rec(1, 1, 1, 50);
    unknown.cost_nano = 0;
    unknown.unpriced = 4;
    d.records = vec![rec(0, 0, 0, 100), rec(8, 0, 0, 50), unknown];
    let s = summarize(&d, Range::Days7, None);
    assert_eq!((s.cost.value, s.cost.delta_pct), (300, Some(100)));
    assert_eq!(s.unpriced, 4);
    let cost = |nano, unpriced| Cost { nano, unpriced };
    let costs: Vec<Cost> = s.models.iter().map(|m| m.cost).collect();
    assert_eq!(costs, [cost(300, 0), cost(0, 4)]);
    assert_eq!(s.agents[1].cost, cost(0, 4));
    assert_eq!(s.mini[2].iter().sum::<u64>(), 300);
}

#[test]
fn limits_follow_the_agent_filter_and_not_the_range() {
    let mut d = data();
    let limit = |agent| UsageLimit {
        agent,
        window: "weekly".to_owned(),
        used_permille: 20,
        resets: "Sun 14:05".to_owned(),
    };
    d.limits = vec![limit(1), limit(0), limit(9)];
    let of = |range, agent| summarize(&d, range, agent).limits;
    assert_eq!(of(Range::Days7, None), [0, 1]);
    assert_eq!(of(Range::All, None), [0, 1]);
    assert_eq!(of(Range::Days7, Some(0)), [1]);
    assert_eq!(of(Range::Days7, Some(9)).len(), 0);
}

#[test]
fn out_of_range_indices_are_ignored() {
    let mut d = data();
    let mut bad_day = rec(0, 0, 0, 10);
    bad_day.weekday = 7;
    let mut bad_hour = rec(0, 0, 0, 10);
    bad_hour.hour = 24;
    d.records = vec![
        bad_day,
        bad_hour,
        rec(0, 9, 0, 10),
        rec(0, 0, 9, 10),
        rec(0, usize::MAX, usize::MAX, 10),
        rec(0, 0, 0, 5),
    ];
    let s = summarize(&d, Range::Days7, None);
    assert_eq!(s.input.value, 5);
    assert_eq!(s.tasks.value, 1);
    assert_eq!(summarize(&d, Range::Days7, Some(9)).input.value, 0);
}

#[test]
fn extreme_values_saturate_without_panicking() {
    let mut d = data();
    let mut r = rec(0, 0, 0, u64::MAX);
    r.cached_input = u64::MAX;
    r.output = u64::MAX;
    r.turns = u32::MAX;
    r.tasks = u32::MAX;
    r.ms = u64::MAX;
    r.cost_nano = u64::MAX;
    r.unpriced = u32::MAX;
    let mut p = r.clone();
    p.days_ago = 8;
    p.input = 1;
    d.records = vec![r.clone(), r.clone(), p, rec(u16::MAX, 0, 0, u64::MAX)];
    for range in [Range::Days7, Range::Days30, Range::Days90, Range::All] {
        for agent in [None, Some(0), Some(usize::MAX)] {
            let s = summarize(&d, range, agent);
            assert!(s.cache_pct <= 100);
            for t in s.providers.iter().map(|p| p.1) {
                assert!(t <= 1000);
            }
        }
    }
    let s = summarize(&d, Range::Days7, None);
    assert_eq!(s.input.value, u64::MAX);
    assert_eq!(s.input.delta_pct, Some(i32::MAX));
}
