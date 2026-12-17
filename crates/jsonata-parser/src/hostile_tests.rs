//! Scale and memory tests for hostile parent-ancestry expressions.

use super::{
    ErrorCode, Node, NodeExtras, NodeId, Pair, Part, Program, Slot, Stage, Term, TextRef,
    parse_for_test,
};
use std::mem::size_of;

fn footprint(prog: &Program) -> usize {
    prog.nodes.len() * size_of::<Node>()
        + prog.node_pool.len() * size_of::<NodeId>()
        + prog.pair_pool.len() * size_of::<Pair>()
        + prog.part_pool.len() * size_of::<Part>()
        + prog.term_pool.len() * size_of::<Term>()
        + prog.stage_pool.len() * size_of::<Stage>()
        + prog.slots.len() * size_of::<Slot>()
        + prog.symbols.len() * size_of::<TextRef>()
        + prog.signatures.len() * 64
        + prog.text.len()
        + prog.extras_index.len() * size_of::<u32>()
        + prog.extras.len() * size_of::<NodeExtras>()
}

fn choose_shape(name: &str, n: usize) -> String {
    match name {
        "dot-parents" => format!("{}a", "%. ".repeat(n).replace(' ', "")),
        "a-parent-a-parent" => format!(
            "{}{}b",
            "a.".repeat(n),
            "%. ".repeat(n.saturating_sub(1)).replace(' ', "")
        ),
        "alternating" => format!("{}b", "a.%.".repeat(n)),
        "filters" => format!("a{}", "[%.b]".repeat(n)),
        "parenthesized" => format!("a{}", ".(%.b)".repeat(n)),
        "group" => format!("a.b{{{}e:f}}", "%.c:%.d,".repeat(n)),
        "statements" => format!("a.({}1)", "%;".repeat(n)),
        _ => String::new(),
    }
}

#[test]
fn hostile_shapes_memory_is_linear() {
    for name in [
        "dot-parents",
        "a-parent-a-parent",
        "alternating",
        "filters",
        "parenthesized",
        "group",
        "statements",
    ] {
        let small_name = choose_shape(name, 200);
        let large_name = choose_shape(name, 800);
        let small = match parse_for_test(small_name.as_bytes()) {
            Ok(p) => footprint(&p),
            Err(err) => {
                assert_eq!(err.code, ErrorCode::U1003, "{name} small error");
                0
            }
        };
        let large = match parse_for_test(large_name.as_bytes()) {
            Ok(p) => footprint(&p),
            Err(err) => {
                assert_eq!(err.code, ErrorCode::U1003, "{name} large error");
                0
            }
        };
        if small > 0 && large > 0 {
            assert!(
                large <= small.saturating_mul(8).saturating_add(4096),
                "{name}: footprint grew from {small} to {large}"
            );
        }
    }
}

#[test]
fn hostile_parent_chains_hit_work_budget() {
    let expression = choose_shape("dot-parents", 5000);
    let result = parse_for_test(expression.as_bytes());
    assert!(result.is_err(), "dot parent chain should exceed budget");
    if let Err(err) = result {
        assert_eq!(err.code, ErrorCode::U1003);
    }
    let expression = choose_shape("a-parent-a-parent", 5000);
    let result = parse_for_test(expression.as_bytes());
    assert!(result.is_err(), "a.a.%.% chain should exceed budget");
    if let Err(err) = result {
        assert_eq!(err.code, ErrorCode::U1003);
    }
}

#[test]
fn hostile_shapes_scale_under_budget() {
    for name in [
        "alternating",
        "filters",
        "parenthesized",
        "group",
        "statements",
    ] {
        let expression = choose_shape(name, 2000);
        let start = std::time::Instant::now();
        let result = parse_for_test(expression.as_bytes());
        assert!(
            result.is_ok() || matches!(result, Err(e) if e.code == ErrorCode::U1003),
            "{name} failed unexpectedly"
        );
        assert!(start.elapsed().as_secs_f64() < 5.0, "{name} too slow");
    }
}
