# RuPerms

[![CI](https://github.com/Anhelm/RuPerms/actions/workflows/ci.yml/badge.svg)](https://github.com/Anhelm/RuPerms/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

**English** · [Русский](#русский)

**LuckPerms-style permission groups for [Horizon](https://playhorizon.dev)** —
Minecraft: Java Edition 26.4.1 rewritten in Rust.

RuPerms is a **native mod** that gives a Horizon server the permission model
server owners know from [LuckPerms](https://luckperms.net/)
([GitHub](https://github.com/LuckPerms/LuckPerms), [wiki](https://luckperms.net/wiki/Home)):
users and groups, wildcard nodes, group inheritance, weights, tracks and a
familiar `/rup` command set — wired into Horizon's own
[permission service](#how-it-works) instead of reimplementing command gating.

```
/rup user <user> group add vip
/rup group vip permission set "essentials.*" true
/rup group moderator parent add vip
/rup track promote staff Steve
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
  including the ones gating `/rup`'s own admin usages (node `ruperms.admin`).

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
4. Give yourself admin: the console runs every `/rup` command, and any
   operator level ≥ 3 passes the admin gate (see `op-fallback-level`), so
   just run `/rup user <you> permission set ruperms.admin true` once from the
   console for a non-op account.

## Commands

`rup` and `permissions` are aliases. Every admin usage needs the Boolean node
`ruperms.admin` (declared default: operator level 3); the console and other
no-player sources run them by their usage level. `/rup info` is public.

```text
rup                                     — help
rup info                                — your own groups (public)
rup user <user:ruperms:user> info
rup user <user:ruperms:user> group add <group:ruperms:group>
rup user <user:ruperms:user> group remove <group:ruperms:group>
rup user <user:ruperms:user> parent set <group:ruperms:group>
rup user <user:ruperms:user> permission set <node:ruperms:node> [true|false]
rup user <user:ruperms:user> permission unset <node:ruperms:node>
rup user <user:ruperms:user> clear
rup group create <group:ruperms:group> [weight:integer(0,1000)]
rup group delete <group:ruperms:group>
rup group list
rup group <group:ruperms:group> info
rup group <group:ruperms:group> permission set <node:ruperms:node> [true|false]
rup group <group:ruperms:group> permission unset <node:ruperms:node>
rup group <group:ruperms:group> parent add <parent:ruperms:parent>
rup group <group:ruperms:group> parent remove <parent:ruperms:parent>
rup track list
rup track promote <track:ruperms:track> <user:ruperms:user>
rup track demote <track:ruperms:track> <user:ruperms:user>
rup reload                              — re-read database.json from disk
rup import                              — re-seed missing groups from groups.toml
```

`<user:ruperms:user>` accepts an online player's name, the last name RuPerms
saw (offline users work), or a UUID. `<node:ruperms:node>` validates and
lower-cases patterns; wildcards must be quoted (`"essentials.*"`). Group,
track and node arguments complete from the database as you type.

## Storage

| File | Root | Purpose |
|---|---|---|
| `config/ruperms/config.toml` | `config/` | chat prefix, default group, op fallback level |
| `config/ruperms/groups.toml` | `config/` (server copy per world) | seed group definitions for first start and `/rup import` |
| `ruperms/database.json` | `<world>/horizon-mod-data/` | the authoritative groups, users and tracks |

`database.json` is written atomically after every mutating command. Group
node values are `true`/`false`; there is no stored "unset" — removing an
entry is the way to say "fall through to a broader rule".

## How it works

Horizon has a built-in, typed permission service (`docs/modding/src/how-to/
entities/permission-nodes.md`): mods declare nodes and exactly one handler
answers every query. RuPerms registers the handler id `ruperms:handler`; the
server selects it through `permission-handler=ruperms:handler` in
`server.properties` and asks it for each Boolean node query, synchronously,
on the server thread. RuPerms answers from its in-memory database (never
disk during a query) and re-reads files outside the query path. After a
mutation it calls `player_resend_command_tree` for every affected online
player, so command trees and completions update immediately.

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
matching, precedence, inheritance, JSON/TOML, and the whole `/rup` command
table are pure Rust with unit tests, so the permission semantics can be
tested without a running game. The Horizon glue ([`src/horizon/`](src/horizon))
is thin: hooks, argument types, feedback, persistence.

## Credits

RuPerms is inspired by [LuckPerms](https://luckperms.net/) — the permission
plugin for Minecraft servers ([GitHub](https://github.com/LuckPerms/LuckPerms),
[wiki](https://luckperms.net/wiki/Home)). Its user model, command surface and
precedence rules follow LuckPerms' design; the implementation is original and
targets Horizon's Rust mod API instead of Bukkit/NeoForge.

## License

MIT — see [LICENSE](LICENSE).

---

## Русский

[English](#ruperms) · **Русский**

**Группы прав в стиле LuckPerms для [Horizon](https://playhorizon.dev)** —
Minecraft: Java Edition 26.4.1, переписанный на Rust.

RuPerms — **нативный мод**, который даёт серверу Horizon модель прав, знакомую
владельцам серверов по [LuckPerms](https://luckperms.net/)
([GitHub](https://github.com/LuckPerms/LuckPerms), [вики](https://luckperms.net/wiki/Home)):
пользователи и группы, wildcard-ноды, наследование групп, веса, треки и
привычный набор команд `/rup` — всё поверх собственного
[сервиса прав Horizon](#как-это-работает-1), без собственного перехвата команд.

```
/rup user <игрок> group add vip
/rup group vip permission set "essentials.*" true
/rup group moderator parent add vip
/rup track promote staff Steve
```

- **Ноды** — имена через точку (`essentials.fly`), без учёта регистра, с
  конечными wildcard-ами (`essentials.*`, `*`), которые в командной строке
  всегда нужно брать в кавычки.
- **Группы** — свои наборы нод, `weight` как определитель приоритета,
  ациклическое наследование через родителей, несъёмная группа `default`
  для всех игроков.
- **Приоритет** — побеждает самая специфичная запись; личные записи игрока
  сильнее групп; между группами выигрывает больший вес; оставшиеся ничьи
  решаются детерминированным порядком наследования. Неопределённые ноды
  откатываются к объявленному дефолту ноды, поэтому пустая база ведёт себя
  ровно как ванильные op-уровни.
- **Хранилище** — один JSON-файл на мир
  (`<мир>/horizon-mod-data/ruperms/database.json`), запись после каждого
  изменения; человекочитаемый TOML засеивает первую установку
  (`config/ruperms/groups.toml`).
- **Интеграция с Horizon** — мод предоставляет обработчик прав
  `ruperms:handler`; сервер спрашивает его по каждому Boolean-запросу,
  включая те, что закрывают сами админ-команды `/rup` (нода `ruperms.admin`).

### Требования

| | |
|---|---|
| Horizon | сборка, чей манифест принимает `game = "26.4.1"` и API `0.2` |
| Пиннед-сборка | Horizon `32847fd8…`, horizon-mixins `4b21053b…` (см. `horizon-mod.toml`) |
| Режим | выделенный сервер, LAN-хост или одиночная игра — всё серверное |

### Установка

1. Положите `ruperms-0.1.0.hmod` в папку модов
   (или подключите репозиторий как источник модов лаунчера).
2. **Добавьте одну строку в `server.properties`**:

   ```properties
   permission-handler=ruperms:handler
   ```

   Без неё Horizon использует встроенный обработчик по op-уровням, и RuPerms
   ничего не отвечает (его админ-команды работают, закрытые op-уровнем 3).
   Если строка задана — мод **обязан** стоять: настроенный id обработчика,
   который не предоставляет ни один мод, заставляет Horizon отклонять все
   запросы прав — так задумано, «fail-closed».
3. Запустите сервер. Появятся `config/ruperms/config.toml` и
   `config/ruperms/groups.toml` с документированными дефолтами; при первом
   старте мира база засеивается из `groups.toml`.
4. Выдайте себе админку: консоль исполняет любые команды `/rup`, а любой
   op-уровень ≥ 3 проходит админ-проверку (см. `op-fallback-level`), так что
   для обычного аккаунта достаточно один раз выполнить с консоли
   `/rup user <ник> permission set ruperms.admin true`.

### Команды

`rup` и `permissions` — синонимы. Каждое админ-использование требует
Boolean-ноду `ruperms.admin` (дефолт: op-уровень 3); консоль и прочие
источники без игрока исполняют их по уровню использования. `/rup info`
доступна всем.

```text
rup                                     — помощь
rup info                                — свои группы (открыто всем)
rup user <user:ruperms:user> info
rup user <user:ruperms:user> group add <group:ruperms:group>
rup user <user:ruperms:user> group remove <group:ruperms:group>
rup user <user:ruperms:user> parent set <group:ruperms:group>
rup user <user:ruperms:user> permission set <node:ruperms:node> [true|false]
rup user <user:ruperms:user> permission unset <node:ruperms:node>
rup user <user:ruperms:user> clear
rup group create <group:ruperms:group> [weight:integer(0,1000)]
rup group delete <group:ruperms:group>
rup group list
rup group <group:ruperms:group> info
rup group <group:ruperms:group> permission set <node:ruperms:node> [true|false]
rup group <group:ruperms:group> permission unset <node:ruperms:node>
rup group <group:ruperms:group> parent add <parent:ruperms:parent>
rup group <group:ruperms:group> parent remove <parent:ruperms:parent>
rup track list
rup track promote <track:ruperms:track> <user:ruperms:user>
rup track demote <track:ruperms:track> <user:ruperms:user>
rup reload                              — перечитать database.json с диска
rup import                              — досеять отсутствующие группы из groups.toml
```

`<user:ruperms:user>` принимает ник онлайн-игрока, последнее известное
RuPerms имя (офлайн-игроки работают) или UUID. `<node:ruperms:node>`
валидирует и приводит паттерны к нижнему регистру; wildcard-ы нужно
брать в кавычки (`"essentials.*"`). Аргументы групп, треков и нод
дополняются из базы по мере ввода.

### Файлы

| Файл | Корень | Назначение |
|---|---|---|
| `config/ruperms/config.toml` | `config/` | префикс сообщений, группа по умолчанию, op-фоллбэк |
| `config/ruperms/groups.toml` | `config/` (серверная копия на мир) | группы-заготовки для первого старта и `/rup import` |
| `ruperms/database.json` | `<мир>/horizon-mod-data/` | главный источник: группы, пользователи, треки |

`database.json` атомарно перезаписывается после каждой изменяющей команды.
Значения нод в группах — `true`/`false`; «unset» отдельно не хранится —
удаление записи и означает «провалиться к более общему правилу».

### Как это работает

В Horizon есть встроенный типизированный сервис прав
(`docs/modding/src/how-to/entities/permission-nodes.md`): моды объявляют ноды,
и ровно один обработчик отвечает на каждый запрос. RuPerms регистрирует
обработчик `ruperms:handler`; сервер выбирает его строкой
`permission-handler=ruperms:handler` в `server.properties` и синхронно, на
серверном потоке, спрашивает по каждому Boolean-запросу. RuPerms отвечает из
оперативной базы (никогда не читает диск во время запроса), а файлы
перечитывает вне запроса. После изменения мод вызывает
`player_resend_command_tree` для всех затронутых онлайн-игроков — деревья
команд и подсказки обновляются сразу.

### Сборка из исходников

Репозиторий пиннит одну сборку Horizon; сам лаунчер компилирует нативные
моды, так что для игры сборка здесь не нужна. Для работы над кодом:

```sh
node tools/fetch-sdk.js     # разложит .horizon/sdk/api/crates (пиннед SDK)
cargo test                  # юнит-тесты движка + полная сборка против SDK
```

Внутри песочницы DSH (без Schannel TLS) дополнительно один раз выполните
`node tools/vendor.js .horizon/sdk/api/Cargo.lock vendor`, создайте локальный
(не коммитится) `.cargo/config.toml` на вендоренный каталог и используйте
`cargo test --offline`:

```toml
# .cargo/config.toml (только локально)
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
```

Движок ([`src/core/`](src/core)) намеренно не знает об игре: матчинг нод,
приоритеты, наследование, JSON/TOML и вся таблица команд `/rup` — чистый
Rust с юнит-тестами, поэтому семантику прав можно проверять без запущенной
игры. Клей Horizon ([`src/horizon/`](src/horizon)) тонкий: хуки, типы
аргументов, сообщения, сохранение.

### Благодарности

RuPerms вдохновлён [LuckPerms](https://luckperms.net/) — плагином прав для
серверов Minecraft ([GitHub](https://github.com/LuckPerms/LuckPerms),
[вики](https://luckperms.net/wiki/Home)). Модель пользователей, набор команд
и правила приоритетов следуют дизайну LuckPerms; реализация оригинальная и
нацелена на Rust mod API Horizon вместо Bukkit/NeoForge.

### Лицензия

MIT — см. [LICENSE](LICENSE).
