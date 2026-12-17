//! Parser unit and AST golden-shape tests.

use jsonata_parser::{
    ArgType, ErrorCode, ErrorValue, NodeKind, ParamKind, Program, RegexFlags, ValueLit, parse,
    parse_signature,
};

fn ast(expr: &str) -> String {
    match parse(expr.as_bytes()) {
        Ok(prog) => {
            let mut out = Vec::new();
            prog.write_ast(&mut out);
            String::from_utf8(out).unwrap_or_default()
        }
        Err(err) => format!("ERROR {} {:?} {:?}", err.code, err.position, err.token),
    }
}

fn error(
    expr: &str,
) -> (
    ErrorCode,
    Option<u32>,
    Option<ErrorValue>,
    Option<ErrorValue>,
) {
    match parse(expr.as_bytes()) {
        Ok(_) => (ErrorCode::U1003, None, None, None),
        Err(e) => (e.code, e.position, e.token, e.value),
    }
}

fn parse_ok(expr: &str) -> Option<Program> {
    let result = parse(expr.as_bytes());
    assert!(
        result.is_ok(),
        "parse failed for {expr:?}: {:?}",
        result.err()
    );
    result.ok()
}

#[test]
fn simple_ast_matches_reference() {
    assert_eq!(
        ast("a+1"),
        r#"{"type":"binary","value":"+","position":2,"lhs":{"type":"path","steps":[{"type":"name","value":"a","position":1}]},"rhs":{"type":"number","value":1,"position":3}}"#
    );
    assert_eq!(
        ast(r#"«Hello, {name}»"#),
        r#"{"type":"template","value":"«","position":1,"parts":["Hello, ",{"expression":{"type":"path","steps":[{"type":"name","value":"name","position":13}]},"position":9}]}"#
    );
    assert_eq!(
        ast("($a := 1; $a)"),
        r#"{"type":"block","position":1,"expressions":[{"type":"bind","value":":=","position":6,"lhs":{"type":"variable","value":"a","position":3},"rhs":{"type":"number","value":1,"position":8}},{"type":"variable","value":"a","position":12}]}"#
    );
}

#[test]
fn numbers_follow_behavior() {
    let Some(prog) = parse_ok("[9007199254740993, 9007199254740992.5, 1.0, 1e3]") else {
        return;
    };
    let Some(root) = prog.node(prog.root()) else {
        return;
    };
    let NodeKind::Array { items } = root.kind else {
        return;
    };
    let items = prog.node_list(items);
    assert_eq!(items.len(), 4);
    assert!(matches!(
        items.first().and_then(|&id| prog.node(id)).map(|n| n.kind),
        Some(NodeKind::Int(9_007_199_254_740_993))
    ));
    assert!(matches!(
        items.get(1).and_then(|&id| prog.node(id)).map(|n| n.kind),
        Some(NodeKind::Big(_))
    ));
    assert!(matches!(
        items.get(2).and_then(|&id| prog.node(id)).map(|n| n.kind),
        Some(NodeKind::Int(1))
    ));
    assert!(matches!(
        items.get(3).and_then(|&id| prog.node(id)).map(|n| n.kind),
        Some(NodeKind::Int(1000))
    ));
    let (code, pos, token, _) = error("10e1000");
    assert_eq!(code, ErrorCode::S0102);
    assert_eq!(pos, Some(0));
    assert_eq!(token, Some(ErrorValue::String(b"10e1000".to_vec())));
}

#[test]
fn wild_utf16_and_wtf8() {
    let Some(prog) = parse_ok(r#""\ud800""#) else {
        return;
    };
    let Some(root) = prog.node(prog.root()) else {
        return;
    };
    assert!(matches!(root.kind, NodeKind::String { .. }));
    if let NodeKind::String { text } = root.kind {
        assert_eq!(prog.text(text), [0xED, 0xA0, 0x80]);
    }
    let Some(prog) = parse_ok(r#""\ud800""#) else {
        return;
    };
    let mut out = Vec::new();
    prog.write_ast(&mut out);
    assert_eq!(
        String::from_utf8(out).unwrap_or_default(),
        r#"{"type":"string","value":"\ud800","position":8}"#
    );
    // Positions count UTF-16 code units.
    assert_eq!(
        ast("'😀' & a"),
        r#"{"type":"binary","value":"&","position":6,"lhs":{"type":"string","value":"😀","position":4},"rhs":{"type":"path","steps":[{"type":"name","value":"a","position":8}]}}"#
    );
}

#[test]
fn regex_source_and_flags() {
    let Some(prog) = parse_ok("/a\\/b/im") else {
        return;
    };
    let Some(root) = prog.node(prog.root()) else {
        return;
    };
    assert!(matches!(root.kind, NodeKind::Regex { .. }));
    if let NodeKind::Regex { pattern, flags } = root.kind {
        assert_eq!(prog.text(pattern), b"a\\/b");
        assert_eq!(
            flags,
            RegexFlags::GLOBAL | RegexFlags::IGNORE_CASE | RegexFlags::MULTILINE
        );
        assert_eq!(flags.as_str(), "gim");
    }
    let Some(prog) = parse_ok("/a/m") else {
        return;
    };
    let mut out = Vec::new();
    prog.write_ast(&mut out);
    assert!(
        String::from_utf8(out)
            .unwrap_or_default()
            .contains(r#""flags":"gm""#)
    );
}

#[test]
fn signature_parsing_and_matching() {
    let result = parse_signature(b"<s-n?:n>");
    assert!(result.is_ok());
    let Some(sig) = result.ok() else {
        return;
    };
    assert_eq!(sig.definition(), b"<s-n?:n>");
    let params = sig.params();
    assert_eq!(params.len(), 2);
    assert_eq!(params[0].kind, ParamKind::String);
    assert!(params[0].context);
    assert_eq!(params[0].min, 0);
    assert!(params[0].accepts.contains(ArgType::String));
    assert!(params[0].accepts.contains(ArgType::Missing));
    assert_eq!(params[1].kind, ParamKind::Number);
    assert_eq!(params[1].min, 0);
    assert!(
        sig.match_args(&[ArgType::String, ArgType::Number])
            .is_some()
    );
    assert!(
        sig.match_args(&[ArgType::String, ArgType::String])
            .is_none()
    );

    let result = parse_signature(b"<a<n>+>");
    assert!(result.is_ok());
    let Some(typed) = result.ok() else {
        return;
    };
    assert_eq!(typed.params()[0].subtype.as_deref(), Some(b"n".as_slice()));
    assert!(typed.params()[0].many);

    let result = parse_signature(b"<(sn):x>");
    assert!(result.is_ok());
    let Some(choice) = result.ok() else {
        return;
    };
    assert_eq!(choice.params()[0].kind, ParamKind::Choice);
    assert!(choice.params()[0].accepts.contains(ArgType::String));
    assert!(choice.params()[0].accepts.contains(ArgType::Number));
    assert!(!choice.params()[0].accepts.contains(ArgType::Bool));

    let err = parse_signature(b"<n<n>>");
    assert!(matches!(
        err,
        Err(e) if e.code == jsonata_parser::SignatureErrorCode::S0401 && e.offset == 2
    ));
    let err = parse_signature(b"<(s<n>)>");
    assert!(matches!(
        err,
        Err(e) if e.code == jsonata_parser::SignatureErrorCode::S0402 && e.offset == 1
    ));
}

#[test]
fn parser_errors_match_reference_codes() {
    assert_eq!(error("1=").0, ErrorCode::S0207);
    assert_eq!(error("[1:2]").0, ErrorCode::S0202);
    assert_eq!(error("%").0, ErrorCode::S0217);
    assert_eq!(error("2:=1").0, ErrorCode::S0212);
    assert_eq!(error(r#""\y""#).0, ErrorCode::S0103);
    assert_eq!(error(r#""\u""#).0, ErrorCode::S0104);
    assert_eq!(error("«a}b»").0, ErrorCode::S0108);
    assert_eq!(error("«abc\\").0, ErrorCode::S0103);
    let (code, pos, token, _) = error("λ($arg)<n<n>>{$arg}(5)");
    assert_eq!(code, ErrorCode::S0401);
    assert_eq!(pos, Some(10));
    assert!(token.is_none());
}

#[test]
fn values_and_node_size() {
    let Some(prog) = parse_ok("true") else {
        return;
    };
    assert!(matches!(
        prog.node(prog.root()).map(|n| n.kind),
        Some(NodeKind::Value(ValueLit::Bool(true)))
    ));
    assert_eq!(std::mem::size_of::<jsonata_parser::Node>(), 24);
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Program>();
}

#[test]
fn regex_keeps_raw_pattern_and_exports_v8_source() {
    let Some(prog) = parse_ok_bytes(b"/a\\\nb/") else {
        return;
    };
    assert!(matches!(
        prog.node(prog.root()).map(|n| n.kind),
        Some(NodeKind::Regex { .. })
    ));
    if let Some(NodeKind::Regex { pattern, .. }) = prog.node(prog.root()).map(|n| n.kind) {
        assert_eq!(prog.text(pattern), b"a\\\nb");
    }
    let mut out = Vec::new();
    prog.write_ast(&mut out);
    assert_eq!(
        String::from_utf8(out).unwrap_or_default(),
        r#"{"type":"regex","value":{"regex":"a\\nb","flags":"g"},"position":6}"#
    );

    let Some(prog) = parse_ok_bytes(b"/a\nb/") else {
        return;
    };
    let mut out = Vec::new();
    prog.write_ast(&mut out);
    assert_eq!(
        String::from_utf8(out).unwrap_or_default(),
        r#"{"type":"regex","value":{"regex":"a\\nb","flags":"g"},"position":5}"#
    );

    let Some(prog) = parse_ok_bytes(b"/a\xE2\x80\xA8b/") else {
        return;
    };
    let mut out = Vec::new();
    prog.write_ast(&mut out);
    assert_eq!(
        String::from_utf8(out).unwrap_or_default(),
        r#"{"type":"regex","value":{"regex":"a\\u2028b","flags":"g"},"position":5}"#
    );

    let Some(prog) = parse_ok_bytes(b"/a(b/c)d/") else {
        return;
    };
    let mut out = Vec::new();
    prog.write_ast(&mut out);
    assert_eq!(
        String::from_utf8(out).unwrap_or_default(),
        r#"{"type":"regex","value":{"regex":"a(b\\/c)d","flags":"g"},"position":9}"#
    );

    let (code, pos, _, _) = error("//");
    assert_eq!(code, ErrorCode::S0301);
    assert_eq!(pos, Some(1));

    for (expr, regex) in [("/(?:)/", "(?:)"), ("/[^]/", "[^]"), ("/[]/", "[]")] {
        let Some(prog) = parse_ok(expr) else {
            continue;
        };
        let mut out = Vec::new();
        prog.write_ast(&mut out);
        let text = String::from_utf8(out).unwrap_or_default();
        assert!(
            text.contains(&format!(r#""regex":"{regex}""#)),
            "expr={expr} ast={text}"
        );
    }
}

fn parse_ok_bytes(expr: &[u8]) -> Option<Program> {
    let result = parse(expr);
    assert!(
        result.is_ok(),
        "parse failed for {expr:?}: {:?}",
        result.err()
    );
    result.ok()
}
