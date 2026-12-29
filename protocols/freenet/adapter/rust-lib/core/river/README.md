# River's room contract

`room_contract.wasm` is the code of every River room. A node runs it to decide which changes a room takes, and its hash is a
part of each room's address, so it has to be River's own file, byte for byte.

- From the crate `riverctl` 0.2.38 (`contracts/room_contract.wasm`), LGPL-3.0-only. Source: https://github.com/freenet/river,
  commit `e7abecd8a35692e6168c0d4904d3ee40610bd41e`, `contracts/room-contract`.
- SHA-256 `66216fe52822135ad50743f51d085a2863dbd53e4071a62992142097b60d0b2e`
- BLAKE3 `392571fc44bf854a9a809de9b938c2ec17501f4b152de3a916ff51f17e3d1bb9`, which River's author signed as number 22 of
  `river.room-contract`. A test checks that signature against this file.

To update it, take the file from the newest `riverctl`, move `river-core` to the version that crate uses, and set `OURS` in
`src/session.rs` to the number River's author gave it. `river-core` lists the earlier hashes, from which rooms are moved.
