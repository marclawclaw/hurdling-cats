# matrix-sdk 0.21.0, with one fix

This is the crate from crates.io without its integration tests, plus the two changes proposed in
[matrix-rust-sdk#7661](https://github.com/matrix-org/matrix-rust-sdk/issues/7661), both in
`src/event_cache/caches/thread/`. Without them, a room key that arrives while a new thread is open makes every
later sync fail, and the account gets no more messages.

`git log -p -- src` shows the changes. Remove this directory and the `[patch.crates-io]` sections of
`../Cargo.toml`, `../core/Cargo.toml` and `experiments/matrix/Cargo.toml` once a release has the fix. Until then, `cargo audit` and
`cargo deny` don't report advisories about this crate, because it doesn't come from the registry.
