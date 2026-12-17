//! Stack-safety and nesting-limit tests.

use jsonata_parser::{ErrorCode, parse};

fn nested(depth: usize) -> Vec<u8> {
    let mut expr = vec![b'('; depth];
    expr.push(b'1');
    expr.extend(std::iter::repeat_n(b')', depth));
    expr
}

#[test]
fn deep_nesting_on_two_mb_stack() {
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let accepted = nested(999);
            assert!(parse(&accepted).is_ok());

            let too_deep = nested(1005);
            match parse(&too_deep) {
                Ok(_) => assert_eq!(0, 1),
                Err(err) => assert_eq!(err.code, ErrorCode::U1003),
            }

            // Long flat paths are not nesting: they use stacker growth rather
            // than the syntactic nesting limit.
            let mut path = String::new();
            for i in 0..20_000 {
                if i > 0 {
                    path.push('.');
                }
                path.push('a');
            }
            assert!(parse(path.as_bytes()).is_ok());
            true
        });
    match handle {
        Ok(join) => assert!(matches!(join.join(), Ok(true))),
        Err(_) => assert_eq!(1, 2),
    }
}
