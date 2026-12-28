# RuPerms — design

LuckPerms-style permission groups for **Horizon** (Minecraft: Java Edition 26.4.1 rewritten in
Rust, <https://playhorizon.dev>). RuPerms is a **native mod** that uses only the public mod API
(hooks, commands, config files) — no source mixins, no game-code patches.

## Target platform facts (verified against SDK 32847fd8, game 26.4.1, 2026-12-27)

| Item | Value |
|---|---|
| API contract | `api = "0.2"` in `horizon-mod.toml` |
| Game pin | `horizon = "32847fd831fbc510add5a2596e3350a8df2d0790"` |
| Mixins pin | `mixins = "4b21053b491513f3991272cca1898e39889de06c"` |
| SDK toolchain | Rust 1.99.1 (`toolchain = "1.99.1 58cf8f9c…"` from SDK release notes) |
| Mod id | `ruperms` (`[a-z0-9_]{1,64}`) |
| Crate dep | `horizon-mod-api = { path = ".horizon/sdk/api/crates/horizon-mod-api" }` (lib name `mod_api`, supplied/provisioned by the launcher; `.horizon/` is git-ignored, provisioned locally by `tools/fetch-sdk.js`) |
| Registry deps | none — JSON comes from the SDK's re-exported `mod_api::serde_json` |
| Entry | `#[mod_api::horizon_mod] impl Hooks for RuPermsMod` in `src/lib.rs` |

## Permission model

### Nodes

A node is a dot-separated, **case-insensitive** path (`essentials.fly`). Matching is done on the
lower-cased form. Node names use the Horizon rule (ASCII letters/digits/`_`/`-` segments); the
wildcard `*` is only valid as a whole segment **at the end**: `*`, `essentials.*`. `a.*.b` is
refused at parse time.

Each stored entry carries a **tristate**: `true`, `false`, `unset`. `unset` participates in
precedence (it can shadow a broader `true` from an inherited group with a "not set here" answer)
but never grants by itself.

### Precedence (LuckPerms-style, deterministic)

Candidates are collected for the query node from every source:

1. **Specificity** first: exact name beats `a.*` beats `*`; among wildcards the longer prefix wins.
2. **Source priority** second: the user's own nodes beat group nodes; among groups, the group with
   the higher `weight` wins; equal weights resolve by deterministic inheritance order (breadth-first
   from the user's direct groups, following `parent-groups`, cycles guarded).
3. Within one source and equal specificity, **the `true`/`false` value that was set explicitly on
   that source wins over an inherited `unset`**; if both are `true`/`false` the last one in the
   deterministic collection order wins (documented behaviour, not an error).

If no candidate exists, or every candidate is `unset`, the answer falls back to the node's declared
default from the API (`NodeDefault::Level` → operator level check, `NodeDefault::Nobody` → `false`,
`NodeDefault::Value(v)` → `v`). This is exactly the Horizon "built-in handler" behaviour, so an
empty RuPerms database degrades gracefully to vanilla op levels.

### Groups

* Named `[a-z0-9_-]{1,32}`, created by command or config.
* `default` group exists always, applies to every user, cannot be deleted.
* Each group: `nodes: {pattern: tristate}`, `parent-groups: [..]` (inheritance, acyclic), `weight`
  (int, default 0), optional `display-name` / `prefix` (strings, surfaced in `/rup user info`).
* Inheritance: user effective nodes = own nodes ∪ (BFS over parent groups). A user is member of
  groups via `user.groups` (direct) plus `parent-groups` edges between groups.

### Users

* Keyed by UUID string (`"d0e7…"`). Record: `name` (last seen), `groups` (direct memberships),
  `primary-group` (optional), `nodes` (personal patterns).
* Users are created on first `/rup user <name> …` command (name resolved online via
  `PlayersServerHost::player_by_name`, else refused) and lazily on `player_logged_in`.
* Removal of every group/node leaves the record (harmless) until `/rup user <u> clear` deletes it.

### Contexts, timed permissions, tracks

* v1 ignores query contexts (single global scope); contexts are accepted and ignored (documented).
* Timed/temporary permissions: not in v1 (schema leaves room: entries may gain `expires` later).
* Tracks: `tracks.json`, name → ordered group list; `/rup track <name> promote|demote <user>`
  moves the user along the ladder. `/rup track list`.

## Storage layout

All files are read at server start and rewritten (write-through) on every
mutation via `ServerHost::world_data_files` (root `<world>/horizon-mod-data/`;
writes are atomic per `ConfigFiles::write`). The whole state lives in one
versioned JSON document (parsed and written by our own dependency-free JSON
reader in `src/core/json.rs`):

| File | Content |
|---|---|
| `ruperms/database.json` | `{"version":1,"default-group":"default","groups":{…},"users":{…},"tracks":{…}}` — group defs carry `weight`, `parent-groups`, `nodes` (pattern → bool), optional `display-name`/`prefix`; user records carry `name`, `groups`, `primary-group`, `nodes` |

Config files (per-mod `config/` root, declared via `register_configs`, text parsed by our own
small TOML-subset reader — no external crates):

| File | Keys |
|---|---|
| `ruperms/config.toml` | `chat-prefix = "&8[&bRuPerms&8]"` — message prefix; `default-group = "default"`; `autosave = true` |
| `ruperms/groups.toml` | Default group definitions for a fresh install (`[groups.default]`, `[groups.vip]` with `nodes = [...]` / `inherit = [...]` / `weight = N`), imported on first run and on `/rup import` |

`groups.json` is authoritative once it exists; `groups.toml` is the seed/restore source
(`/rup import` re-adds missing groups from it).

## Horizon permission-service integration

Horizon's server has a **single selected permission handler** (server.properties
`permission-handler=<id>`); RuPerms provides id **`ruperms:handler`**.

* `permission_gather_nodes` — no nodes are declared (we *answer*, we don't own gameplay nodes);
  the hook is subscribed so the service initialises with our presence.
* `permission_gather_handler` — push `ruperms:handler`.
* `permission_handler_query` — the core: resolve node for uuid via engine, answer
  `PermissionValue` matching the node's declared type, or map engine errors to
  `PermissionError`. The answer never reads disk/network (engine state is in-memory); refresh
  happens through commands/hooks outside the query path.
* After mutations that change answers for a player (`/rup user … group add`, permission set…):
  `ServerHost::player_resend_command_tree(player)` for every online affected player.

Installation therefore is: drop `ruperms-<v>.hnmod` into mods + add
`permission-handler=ruperms:handler` to `server.properties`. Without the server.properties line
Horizon uses its built-in op-level handler (RuPerms commands still work; node-gated usages fall
back to op defaults). With the line set but the mod missing, queries refuse closed (Horizon's
documented fail-safe) — README warns about this.

## Commands

Registered via `register_node_commands` (admin usages gated by Boolean node `ruperms.admin`,
default `NodeDefault::Level(3)`) and `register_commands` (public `info` usage, level 0).
Execution via `run_mod_command` (`Flow::Cancel`). Custom argument types registered in `register`:

| Type id | Kind | Behaviour |
|---|---|---|
| `ruperms:node` | Quotable | validates node pattern (wildcards ok inside quotes), lower-cases; completions suggest known patterns from the model |
| `ruperms:group` | Word | validates group name, suggests existing groups |
| `ruperms:track` | Word | validates track name, suggests tracks |
| `ruperms:state` | Word (`ChoiceArgument`) | `true` / `false` / `unset` |

Usages (all admin ones share node `ruperms.admin`; console/command-blocks run them by level 3):

```text
rup                                     — help
rup info                                — your own groups (level 0, plain command)
rup user <user:ruperms:user> info
rup user <user:ruperms:user> group add <group:ruperms:group>
rup user <user:ruperms:user> group remove <group:ruperms:group>
rup user <user:ruperms:user> parent set <group:ruperms:group>
rup user <user:ruperms:user> permission set <node:ruperms:node> [state:ruperms:state]
rup user <user:ruperms:user> permission unset <node:ruperms:node>
rup user <user:ruperms:user> clear
rup group create <group:ruperms:group> [weight:integer(0,1000)]
rup group delete <group:ruperms:group>                         (default group protected)
rup group list
rup group <group:ruperms:group> info
rup group <group:ruperms:group> permission set|unset <node:ruperms:node> [state]
rup group <group:ruperms:group> parent add|remove <parent:ruperms:parent>
rup track list
rup track promote|demote <track:ruperms:track> <user:ruperms:user>
rup reload                              — re-read json+toml from disk
rup import                              — re-seed missing groups from groups.toml
```

`<user:ruperms:user>` is our own argument type: it accepts an online player's
name, the last name RuPerms saw (so offline users work), or a UUID in any
common spelling, and canonicalizes to our hex key. Wildcards in
`<node:ruperms:node>` need quotes (the `Quotable` kind), e.g.
`permission set "essentials.*" true`.

## Event hooks

| Hook | Use |
|---|---|
| `register` | register the four argument types |
| `register_configs` | declare `config.toml`, `groups.toml` defaults |
| `config_reloading` | re-parse config text, apply prefix/default-group |
| `server_about_to_start` | load groups/users/tracks (memory-only afterwards) |
| `permission_gather_nodes` / `permission_gather_handler` | service integration (above) |
| `permission_handler_query` | the resolver |
| `player_logged_in` | record name/uuid, ensure default group, resend tree if answers changed |
| `player_logged_out` | persist user name |
| `register_commands` / `register_node_commands` | usages (above) |
| `run_mod_command` | dispatch + feedback via `CommandSource` |

## Crate layout (one package, modules; no registry deps)

```text
src/lib.rs        — mod entry, static runtime handle, Hooks impl
src/core/mod.rs   — pure engine (no mod_api types except serde_json value shapes)
  src/core/node.rs      — pattern parse/match/specificity
  src/core/tristate.rs  — True/False/Unset
  src/core/model.rs     — Group/User/Database, BFS inheritance, precedence resolution
  src/core/store.rs     — JSON (de)serialization ↔ serde_json::Value
  src/core/toml_lite.rs — minimal TOML subset reader for config files
  src/core/commands.rs  — pure command-table: parse literals/args → Op → Result lines
src/horizon/mod.rs — glue: hooks, text rendering, player lookups, persistence calls
tests/…            — engine unit tests (cargo test, no game needed)
```

The core never touches host traits, so the whole model, precedence, serialization, and command
semantics are unit-testable in the sandbox with plain `cargo test`. The `horizon` glue module is
checked with `cargo check` against the SDK path dependency (provisioned by `tools/fetch-sdk.js`).

## Message style

Prefix from config (plain text by default — colour codes depend on how
Horizon's `Text::literal` renders legacy `§`, kept for a later version);
plain `Text::literal` lines (no lang files in v1). Feedback goes through
`CommandSource`-aware helpers: player → `player.tell`, console →
`host.commands().feedback`.
