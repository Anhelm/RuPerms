# RuPerms

[![CI](https://github.com/Anhelm/RuPerms/actions/workflows/ci.yml/badge.svg)](https://github.com/Anhelm/RuPerms/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

**LuckPerms-style permission groups for [Horizon](https://playhorizon.dev)** —
Minecraft: Java Edition 26.4.1 rewritten in Rust.

RuPerms is a **native mod** that gives a Horizon server the permission model
server owners know from LuckPerms: users and groups, wildcard nodes, group
inheritance, weights, tracks and a familiar `/lp` command set — wired into
Horizon's own [permission service](#how-it-works) instead of reimplementing
command gating.

```
/lp user <user> group add vip
/lp group vip permission set "essentials.*" true
/lp group moderator parent add vip
/lp track promote staff Steve
```

- **Nodes** — dot-separated names (`essentials.fly`), case-insensitive, with
  trailing wildcards (`essentials.*`, `*`) that always need quotes on the
  command line.
- **Groups** — own node sets, `weight` as the tie-breaker, acyclic
  inheritance via parents, an indestructible `default` group for everyone.
- **Precedence** — the most specific entry wins; the user's own entries beat
  groups; between groups the higher weight wins; remaining ties resolve by
  deterministic inheritance order. Unset nodes fall back to the node's
  declared default, so an empty database behaves exactly like vanilla
  operator levels.
- **Storage** — one JSON file per world (`<world>/horizon-mod-data/ruperms/
  database.json`), written through on every change; human-editable TOML
  seeds the first install (`config/ruperms/groups.toml`).
- **Horizon integration** — provides the permission handler
  `ruperms:handler`; Horizon's server asks it for every Boolean node query,
  including the ones gating `/lp`'s own admin usages (node `ruperms.admin`).

## Requirements

| | |
|---|---|
| Horizon | a build whose manifest accepts `game = "26.4.1"` and API `0.2` |
| Pinned build | Horizon `32847fd8…`, horizon-mixins `4b21053b…` (see `horizon-mod.toml`) |
| Runtime | dedicated server, LAN host or single player — everything is server-side |

## Installation

1. Put `ruperms-0.1.0.hmod` into your mods folder
   (or clone this repo into the launcher's mod sources).
2. **Add one line to `server.properties`**:

   ```properties
   permission-handler=ruperms:handler
   ```

   Without it Horizon uses its built-in operator-level handler and RuPerms
   answers nothing (its admin commands still work, gated by op level 3).
   With the line set, the mod **must** be installed: a configured handler id
   that no mod provides makes Horizon refuse every permission query — by
   design, fail-closed.
3. Start the server. `config/ruperms/config.toml` and
   `config/ruperms/groups.toml` appear with documented defaults; the first
   world start seeds the database from `groups.toml`.
4. Give yourself admin: the console runs every `/lp` command, and any
   operator level ≥ 3 passes the admin gate (see `op-fallback-level`), so
   just run `/lp user <you> permission set ruperms.admin true` once from the
   console for a non-op account.

## Commands

`lp` and `permissions` are aliases. Every admin usage needs the Boolean node
`ruperms.admin` (declared default: operator level 3); the console and other
no-player sources run them by their usage level. `/lp info` is public.

```text
lp                                     — help
lp info                                — your own groups (public)
lp user <user:ruperms:user> info
lp user <user:ruperms:user> group add <group:ruperms:group>
lp user <user:ruperms:user> group remove <group:ruperms:group>
lp user <user:ruperms:user> parent set <group:ruperms:group>
lp user <user:ruperms:user> permission set <node:ruperms:node> [true|false]
lp user <user:ruperms:user> permission unset <node:ruperms:node>
lp user <user:ruperms:user> clear
lp group create <group:ruperms:group> [weight:integer(0,1000)]
lp group delete <group:ruperms:group>
lp group list
lp group <group:ruperms:group> info
lp group <group:ruperms:group> permission set <node:ruperms:node> [true|false]
lp group <group:ruperms:group> permission unset <node:ruperms:node>
lp group <group:ruperms:group> parent add <parent:ruperms:parent>
lp group <group:ruperms:group> parent remove <parent:ruperms:parent>
lp track list
lp track promote <track:ruperms:track> <user:ruperms:user>
lp track demote <track:ruperms:track> <user:ruperms:user>
lp reload                              — re-read database.json from disk
lp import                              — re-seed missing groups from groups.toml
```

`<user:ruperms:user>` accepts an online player's name, the last name RuPerms
saw (offline users work), or a UUID. `<node:ruperms:node>` validates and
lower-cases patterns; wildcards must be quoted (`"essentials.*"`). Group,
track and node arguments complete from the database as you type.

## Storage

| File | Root | Purpose |
|---|---|---|
| `config/ruperms/config.toml` | `config/` | chat prefix, default group, op fallback level |
| `config/ruperms/groups.toml` | `config/` (server copy per world) | seed group definitions for first start and `/lp import` |
| `ruperms/database.json` | `<world>/horizon-mod-data/` | the authoritative groups, users and tracks |

`database.json` is written atomically after every mutating command. Group
node values are `true`/`false`; there is no stored "unset" — removing an
entry is the way to say "fall through to a broader rule".

## Building from source

The repo pins one Horizon build; the launcher compiles native mods itself,
so day-to-day you never build here. To work on the code:

```sh
node tools/fetch-sdk.js     # provisions .horizon/sdk/api/crates (pinned SDK)
cargo test                  # engine unit tests + full compile against the SDK
```

Inside the DSH sandbox (no Schannel TLS), additionally run
`node tools/vendor.js .horizon/sdk/api/Cargo.lock vendor` once, create a
local (not committed) `.cargo/config.toml` pointing at the vendored
directory, and use `cargo test --offline`:

```toml
# .cargo/config.toml (local only)
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
```

The engine ([`src/core/`](src/core)) is deliberately game-agnostic: node
matching, precedence, inheritance, JSON/TOML, and the whole `/lp` command
table are pure Rust with unit tests, so the permission semantics can be
tested without a running game. The Horizon glue ([`src/horizon/`](src/horizon))
is thin: hooks, argument types, feedback, persistence.

## Design

See [DESIGN.md](DESIGN.md) for the full model: precedence rules, the
permission-service contract, storage layout, and the hook inventory.

## License

MIT — see [LICENSE](LICENSE).
