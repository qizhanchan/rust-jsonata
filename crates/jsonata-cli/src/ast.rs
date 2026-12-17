//! `jsonata ast`: one request per line, one AST or error response per line.

use std::process::ExitCode;

use crate::protocol;

pub(crate) fn run() -> ExitCode {
    protocol::run_protocol(|line| {
        let mut out = Vec::new();
        let request = match protocol::decode_request(line) {
            Ok(request) => request,
            Err(_) => {
                out.extend_from_slice(b"{\"id\":null,\"code\":\"D2001\"}");
                return out;
            }
        };
        out.push(b'{');
        protocol::append_id_field(&mut out, &request.store, request.id);
        match jsonata_parser::parse(request.expr_bytes()) {
            Ok(program) => {
                out.extend_from_slice(b",\"ast\":");
                program.write_ast(&mut out);
            }
            Err(err) => protocol::append_parse_error(&mut out, &err),
        }
        out.push(b'}');
        out
    })
}
