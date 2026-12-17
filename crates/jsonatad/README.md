# jsonatad

HTTP rule service built on the `jsonata` crate of this repository. It stores versioned rules on
disk and evaluates requests on a fixed pool of worker threads with large
stacks, bounded queues, request-body accounting, bearer authentication, and
graceful shutdown.

## Running

```sh
cargo build --release -p jsonatad
./target/release/jsonatad --addr 127.0.0.1:8090 --data-dir ./data
```

## Flags

Sizes accept an integer with optional `K`/`M`/`G` suffix (binary multiples,
case-insensitive) or `B`. Durations accept milliseconds as an integer or a
unit suffix such as `5s`, `500ms`, `1m30s`.

| Flag | Default | Description |
|---|---|---|
| `--addr` | `127.0.0.1:8090` | Listen address. A non-loopback address requires `JSONATAD_TOKEN`. |
| `--data-dir` | `./data` | Rule directory: one subdirectory per rule, one JSON file per version. |
| `--max-body` | `40M` (41,943,040) | Maximum request body size in bytes. |
| `--max-expression` | `1M` (1,048,576) | Maximum expression length in bytes. |
| `--eval-timeout` | `5000` (5 s) | Per-evaluation time limit passed to the engine. |
| `--eval-memory` | `512M` (536,870,912) | Per-evaluation memory limit in bytes. |
| `--session-retain` | `16M` (16,777,216) | Maximum session capacity retained between evaluations. |
| `--workers` | CPU cores | Number of evaluation worker threads, each with a stack of at least 64 MiB. |
| `--queue` | `1024` | Maximum number of queued jobs; full queue returns 503 + `Retry-After`. |
| `--keep-versions` | `20` | Number of recent versions kept per rule. |
| `--profile` | `standard` | Evaluation profile: `standard` or `decimal`. `decimal` only switches `$sum` to exact decimal addition (numbers or decimal strings; `undefined` → 0; non-array argument returned unchanged); `$moment` and `$unescapeHtml` are available in both profiles. |
| `--bindings` | none | Directory of `<name>.json` global lookup tables loaded once at startup and shared by all workers. Invalid names or JSON are refused at startup with the offending filename. |
| `--max-inflight-bytes` | `1G` (1,073,741,824) | Total request-body bytes allowed while being received or held by jobs. |
| `--request-timeout` (aliases `--http-timeout`, `--io-timeout`, `--header-timeout`, `--body-timeout`) | `60s` | Timeout for request headers and for reading the whole request body. |

`JSONATAD_TOKEN` (environment) enables bearer authentication for every path
except `/healthz`. The token is compared in constant time and never logged.

## HTTP API

| Method | Path | Description |
|---|---|---|
| `PUT` | `/v1/rules/{name}` | Body `{"expression":"..."}`. `400` on compile failure; returns `{"version":N}`. |
| `GET` | `/v1/rules` | Lists rules with `latest_version` and `updated_at`. |
| `GET` | `/v1/rules/{name}` | Returns a version's expression (`?version=N` for an old version). |
| `DELETE` | `/v1/rules/{name}` | Deletes the rule; keeps a `last` marker so version numbers are never reused. |
| `POST` | `/v1/rules/{name}/evaluate` | Body is raw input JSON; optional `?version=N`. Returns `{"result": ...}` or `{}` when undefined. |
| `POST` | `/v1/evaluate` | Body `{"expression","input","bindings"}`; evaluates without storing. |
| `GET` | `/healthz` | Health check (no authentication). |
| `GET` | `/metrics` | Prometheus text metrics. |

Rule names match `[A-Za-z0-9._-]{1,128}` and cannot be `.` or `..`.
Errors use `{"error":{"code","message","position","token"}}` with optional
`position`/`token`. Unknown paths return 404 JSON, wrong methods return 405
with `Allow`, `HEAD` works wherever `GET` does, and every response has
`Content-Length` and the appropriate `Content-Type`.

Request bodies are limited while streaming: an oversized declared
`Content-Length` gets 413 before reading; chunked bodies stop as soon as they
exceed the limit. Early error responses whose body was not read send FIN and
briefly drain inbounds (at most 1 s / 1 MiB) in a detached task so the peer
reliably receives the complete error response without delaying shutdown.

Metrics include `jsonatad_requests_total`, per-rule
`jsonatad_rule_requests_total` / `jsonatad_rule_duration_seconds`,
`jsonatad_request_duration_seconds`, `jsonatad_active_evaluations`,
`jsonatad_queue_length`, `jsonatad_inflight_body_bytes`, and
`jsonatad_log_lines_dropped_total`. Logs are JSON lines on stderr, one per
request, with rule, version, status, duration, error code, and queue wait.

## curl examples

```sh
./target/release/jsonatad --addr 127.0.0.1:8090 --data-dir ./data
```

```text
$ curl -sS -i http://127.0.0.1:8090/healthz
HTTP/1.1 200 OK
content-type: application/json
content-length: 15
date: Wed, 16 Dec 2026 18:33:58 GMT

{"status":"ok"}
$ curl -sS -X PUT http://127.0.0.1:8090/v1/rules/demo -d '{"expression":"a + b"}'
{"version":1}
$ curl -sS http://127.0.0.1:8090/v1/rules
{"rules":[{"name":"demo","latest_version":1,"version":1,"updated_at":1797446038140}]}
$ curl -sS http://127.0.0.1:8090/v1/rules/demo
{"name":"demo","version":1,"latest_version":1,"created_at":1797446038140,"expression":"a + b"}
$ curl -sS -X PUT http://127.0.0.1:8090/v1/rules/demo -d '{"expression":"a + b + 1"}'
{"version":2}
$ curl -sS 'http://127.0.0.1:8090/v1/rules/demo?version=1'
{"name":"demo","version":1,"latest_version":2,"created_at":1797446038140,"expression":"a + b"}
$ curl -sS -X POST http://127.0.0.1:8090/v1/rules/demo/evaluate -d '{"a":1,"b":2}'
{"result":4}
$ curl -sS -X POST 'http://127.0.0.1:8090/v1/rules/demo/evaluate?version=1' -d '{"a":1,"b":2}'
{"result":3}
$ curl -sS -X POST http://127.0.0.1:8090/v1/evaluate -d '{"expression":"x * 2","input":{"x":4}}'
{"result":8}
$ curl -sS -X POST http://127.0.0.1:8090/v1/evaluate -d '{"expression":"a + $c","input":{"a":1},"bindings":{"c":3}}'
{"result":4}
$ curl -sS -X POST http://127.0.0.1:8090/v1/evaluate -d '{"expression":"a","input":{"a":9007199254740993}}'
{"result":9007199254740993}
$ curl -sS -X POST http://127.0.0.1:8090/v1/rules/missing/evaluate -d '{}'
{"error":{"code":"not_found","message":"rule not found"}}
$ curl -sS http://127.0.0.1:8090/metrics | head -n 15
# HELP jsonatad_requests_total HTTP requests by status.
# TYPE jsonatad_requests_total counter
# HELP jsonatad_rule_requests_total Rule requests by rule and status.
# TYPE jsonatad_rule_requests_total counter
# HELP jsonatad_request_duration_seconds Request duration histogram.
# TYPE jsonatad_request_duration_seconds histogram
# HELP jsonatad_rule_duration_seconds Rule evaluation/request duration histogram.
# TYPE jsonatad_rule_duration_seconds histogram
# HELP jsonatad_active_evaluations Current evaluations.
# TYPE jsonatad_active_evaluations gauge
# HELP jsonatad_queue_length Pending evaluation jobs.
# TYPE jsonatad_queue_length gauge
# HELP jsonatad_inflight_body_bytes Request body bytes currently in flight.
# TYPE jsonatad_inflight_body_bytes gauge
# HELP jsonatad_log_lines_dropped_total Log lines dropped when the queue was full.

$ curl -sS -X DELETE http://127.0.0.1:8090/v1/rules/demo
{"deleted":true}
$ curl -sS http://127.0.0.1:8090/v1/rules/demo
{"error":{"code":"not_found","message":"rule not found"}}
$ curl -sS -X POST http://127.0.0.1:8090/healthz
{"error":{"code":"method_not_allowed","message":"method not allowed"}}
$ curl -sS http://127.0.0.1:8090/nope
{"error":{"code":"not_found","message":"not found"}}
$ curl -sS -X PUT http://127.0.0.1:8090/v1/rules/demo -d '{"expression":"1 +"}'
{"error":{"code":"S0207","message":"Unexpected end of expression","position":3,"token":"(end)"}}
```

```sh
# Generate a token into a mode-0600 file and export it without putting the
# token on a command line (the file contains JSONATAD_TOKEN=<random hex>).
(umask 077; printf 'JSONATAD_TOKEN=%s\n' "$(openssl rand -hex 32)" > jsonatad.env)
set -a; . ./jsonatad.env; set +a
./target/release/jsonatad --addr 127.0.0.1:8091 --data-dir ./data-auth
```

For curl, store the header in a mode-0600 file and pass the file with `-H @FILE`
instead of a literal token argument:

```sh
(umask 077; printf 'Authorization: Bearer %s\n' "$JSONATAD_TOKEN" > auth_header)
curl -sS -i http://127.0.0.1:8091/v1/rules
curl -sS -H @auth_header -X PUT http://127.0.0.1:8091/v1/rules/demo -d '{"expression":"1 + 1"}'
```

```text
$ curl -sS -i http://127.0.0.1:8091/v1/rules
HTTP/1.1 401 Unauthorized
content-type: application/json
content-length: 77
www-authenticate: Bearer
date: Wed, 16 Dec 2026 20:00:31 GMT

{"error":{"code":"unauthorized","message":"missing or invalid bearer token"}}
$ curl -sS -H @auth_header -X PUT http://127.0.0.1:8091/v1/rules/demo -d '{"expression":"1 + 1"}'
{"version":1}
```

## Global bindings example

With a bindings directory containing `regions_map.json`:

```json
{"CN":{"iso3":"CNC"},"US":{"iso3":"USA"}}
```

```sh
./target/release/jsonatad --addr 127.0.0.1:8092 --data-dir ./data-bind \
  --profile decimal --bindings ./bindings
```

```text
$ curl -sS -X PUT http://127.0.0.1:8092/v1/rules/lookup -d '{"expression":"$lookup($regions_map, code).iso3"}'
{"version":1}
$ curl -sS -X POST http://127.0.0.1:8092/v1/rules/lookup/evaluate -d '{"code":"CN"}'
{"result":"CNC"}
$ curl -sS -X POST http://127.0.0.1:8092/v1/evaluate -d '{"expression":"$lookup($regions_map, code).iso3","input":{"code":"CN"},"bindings":{"regions_map":{"CN":{"iso3":"SHADOW"}}}}'
{"result":"SHADOW"}
```
