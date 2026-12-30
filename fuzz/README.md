# Fuzz targets

What a stranger can send and what lies in a world folder goes through the parsers listed in
`src/lib.rs`: play, login and configuration packets, frames, NBT, SNBT, items, command lines, Anvil
regions and chunks, `.fworld` files, RCON packets and what a proxy says about a player.

A target fails on a panic, on a value that does not survive being written and read again, on more
memory than its limit (a fixed part and a multiple of the input) and on an input that takes too long.

```
rustup toolchain install nightly
cargo install cargo-fuzz --locked
cargo run -p ferrite-fetch                       # once: the command and block reports
cargo +nightly fuzz run -s none play -- -timeout=10 -max_len=65536
```

An input that once failed goes into `regressions/<target>/`; `cargo test` in this folder replays
them. Report a problem that a stranger can use against a running server privately, and do not
describe it in a commit message or an issue before a release has the fix.

`hostile_tests.rs` in `crates/ferrite-server/src/game/region/` does the same for sequences of packets in a
running region, and `tools/hostile_load.py` for a whole server on this machine.
