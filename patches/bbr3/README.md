# Bbr3Lfn

[Bbr3Lfn](../../src/bbr3/lfn.rs) is an opt-in BBRv3 controller for long fat
networks with background packet loss. Select it with `Bbr3LfnConfig`.
The default `Bbr3Config` behavior is unchanged.

```rust
use std::sync::Arc;
use quinn_congestions::bbr3::Bbr3LfnConfig;

let mut transport = quinn::TransportConfig::default();
transport.congestion_controller_factory(Arc::new(Bbr3LfnConfig::default()));
```

Both factories use the same default initial congestion window. Set it in
bytes with `initial_window`. The QUIC receive window is configured separately.

## Loss handling

- **V1 and V7** keep the short-term bandwidth and inflight bounds on exempt
  Cruise or Down rounds. Unset bounds stay unset. Previous cuts remain in force.
- **V2** counts only losses from the current probe toward its loss threshold.
  Older losses still enter recovery and update the loss counters.
- **V3** still ends the Up phase when probe loss exceeds 2%. It can preserve
  an existing long-term inflight limit if the sender has data, the queue is
  low, and the probe loss rate is at most the smaller loss rate of the two
  preceding complete Cruise rounds. Each round must cover at least 64
  segments and have a loss rate above 2% and at most 20%. The last sample
  expires after six minimum RTTs.

The low-queue check requires a minimum RTT measurement at most 15 seconds
old, an RTT below 1.2 times that minimum, and volume at most 1.15 times the
estimated bandwidth-delay product. ECN and persistent congestion retain
their normal response. Loss tolerance can delay the response to real congestion.

Startup is unchanged. An early loss exit can set a low long-term limit.
The guard can prevent further cuts but adds no recovery step to raise it.

## Patch series

- [0001-port-to-quinn-congestions.patch](0001-port-to-quinn-congestions.patch) (imports, ACK adapter for tests, metrics)
- [0002-loss-exemption-and-probe-attribution.patch](0002-loss-exemption-and-probe-attribution.patch) (existing optional V1, V2)
- [0003-bbr3-lfn.patch](0003-bbr3-lfn.patch) (LFN factory, strict guard, deferral, tests)

## Replay and baseline upgrades

Use Python 3.11+, Git, and nightly `rustfmt`. From the repository root, pass
the path to a local [Quinn clone](https://github.com/Tipuch/quinn) containing
the commit in `package.metadata.bbr3.upstream-rev` in [Cargo.toml](../../Cargo.toml).
The controller uses the published `wind-quinn` and `wind-quinn-proto` packages.
Their exact versions must match and include the upstream commit's short hash.

```sh
python patches/bbr3/replay.py ../quinn
```

[The script](replay.py) reads committed blobs with `git show`, formats the
Rust sources using the repository settings and applies the patches in order
in a temporary directory. It compares every file in [src/bbr3](../../src/bbr3),
including the MIT license, ignoring CRLF differences. Neither checkout is
modified. Normal Cargo builds use the checked-in sources.

1. Update both Wind version pins and the full `upstream-rev` together, then
   refresh `Cargo.lock`. Review upstream
   file and license changes. The importer expects `mod.rs` and `max_filter.rs`
   under `quinn-proto/src/congestion/bbr3` and the root `LICENSE-MIT`.
2. Run `python patches/bbr3/replay.py ../quinn --output review` to export
   into a new directory. Review `review/src/bbr3` before updating the crate.
3. To refresh one patch, export the preceding stage to a new directory
   `a`. Use `--through 0` for the formatted baseline or `--through 1` or
   `--through 2` for the first one or two patches. Prepare the desired
   post-patch sources in `b/src/bbr3` without any later changes.
   For example, to refresh only the final patch after editing the LFN code,
   copy the current `src/bbr3` to `b/src/bbr3` and run

   ```sh
   python patches/bbr3/replay.py ../quinn --through 2 --output a
   git diff --no-index --no-prefix --output=lfn.patch a/src/bbr3 b/src/bbr3
   ```

   Git exits with status 1 when it finds differences. Review `lfn.patch`
   before replacing `0003-bbr3-lfn.patch`.
4. Replay the full series again without `--output`. Run
   `cargo +nightly fmt --all --check`, `cargo clippy --all-targets` and `cargo test`.
