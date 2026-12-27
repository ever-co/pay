# crates/

The Rust workspace, tiered (see `docs/03-architecture.md` §2).

```
core/ test-utils/                                  T0
plugin-api/ contracts/{rail,policy,time,identity,notify,export}/   T1
db/ ledger/ engine/ auth/ realtime/                T2
plugin-host/                                       T3
plugins/*                                          T4  — everything else is a plugin; no sibling edges
action/ api/ worker/ server/ cli/ sdk-rust/        T5
integration-tests/                                 T6
```
