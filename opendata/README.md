# opendata

Open network data from one home server, free under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

**Archived.** The data lives on at [ip.tn3w.dev/downloads](https://ip.tn3w.dev/downloads/), renewed all the time.
Old links to `data.tn3w.dev` lead there. The repository `tn3w/opendata` and its releases are gone.

| file | content |
| --- | --- |
| [`rdns-v4.tsv.xz`](https://ip.tn3w.dev/downloads/rdns-v4.tsv.xz) | every IPv4 PTR record in one file, `address<TAB>hostname`, sorted, new on Sundays |
| [`rdns/v4/`](https://ip.tn3w.dev/downloads/rdns/v4/) | the same as one file for each /16, for single networks |
| [`abuse.json`](https://ip.tn3w.dev/downloads/abuse.json) | addresses that attacked the server |
| [`crawlers.json`](https://ip.tn3w.dev/downloads/crawlers.json) | non-browser clients, with user agents |

`abuse.tsv`, `abuse.txt` and `crawlers.txt` no longer exist. For a firewall use
[`blocklist.netset`](https://ip.tn3w.dev/downloads/blocklist.netset).

```sh
curl -LO https://ip.tn3w.dev/downloads/rdns-v4.tsv.xz
curl https://ip.tn3w.dev/ptr/8.8.8.8
```

To copy all records take the single file, not the tens of thousands of files in `rdns/v4/`.

## Code

| path | does |
| --- | --- |
| `rdns/` | `rdns scan <dir>`: walks `in-addr.arpa`; NXDOMAIN on a /8, /16 or /24 prunes it, so most of IPv4 is never queried one address at a time. UDP, pipelined TCP and DoT to public resolvers, a congestion window per connection. `rdns lookup <dir> <ip>` answers from the result. |
| `src/` | `opendata api` (lookups over a unix socket), `opendata watch` (abuse and crawler lists from Caddy's JSON access log), `opendata curate` (`abuse.json` + iplore database → `abuse.tsv`) |
| `site/` | the former data.tn3w.dev as one program: the page, the files and reverse DNS lookups. `src/lib.rs` exposes its routes as an `axum::Router`, `cargo run --release -- <directory>` in `site/` runs it on its own. |
| `units/` | systemd units and the upload script |

`opendata watch` reads its abuse rules from a private file, so attack tools cannot learn
them. `rules.example.json` shows the format.

```sh
cargo build --release
RDNS_RESOLVERS=resolvers.txt target/release/rdns scan public/rdns
```

Code is MIT, data is CC0.
