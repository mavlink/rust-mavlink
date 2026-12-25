# C parser parity

Both parsers dump the accepted frames as hex, one frame per line. The Rust
dumper runs with `wip-messages` because the pinned C headers include those messages.

- `real_mavlink_stream.bin` is a raw serial capture from a Holybro Pixhawk 4 Mini.
  Rust must return every frame accepted by C in the same order.
- `../log.raw` must produce the same 1,426 frames in both parsers.
