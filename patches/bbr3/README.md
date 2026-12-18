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

On a long, high-bandwidth path, packets can be lost even when the queue is
short. If every probe sees that background loss, the sender can repeatedly
lower its estimate of how much data the path can carry.

V1, V2, V3 and V7 are experiment labels from the development of this
controller. The gaps reflect which changes were retained. Selecting
`Bbr3LfnConfig` enables all four together. The numbers are independent of
the BBR version and the patch application order.

During bandwidth probing (ProbeBW), the sender maintains a steady rate in
Cruise, tests for spare capacity in Up and drains the queue in Down.

### Should a loss tighten the short-term bounds?

In a low-queue Cruise or Down round, two changes work together.

- **Skip the reduction (V1).** Keep the current short-term bounds on
  bandwidth and bytes in flight. Earlier reductions remain in force.
- **Leave unset bounds unset (V7).** Even if the sender skips the reduction,
  initializing a bound can pin the window at its current size. V7 skips
  that initialization too.

### Which losses belong to this probe?

**Attribute losses by send time (V2).** A packet sent during Cruise can be
declared lost during Up. It still counts toward loss statistics and recovery.
Only losses of packets sent in the current Up phase count toward the probe's
loss threshold. Late feedback for those packets counts until the probe's
feedback window closes.

### Should a failed probe lower the long-term limit?

**Compare probe loss with background loss (V3).** Probe loss above 2% still
ends Up. The sender can keep its existing long-term limit on bytes in flight
if the probe sample is not application-limited, the queue is low and probe
loss does not exceed the background estimate.

The estimate is the lower loss rate of the two preceding complete Cruise
rounds. Both rounds must pass the low-queue check, cover at least 64
segments' worth of data each and have loss above 2% and at most 20%.
The estimate expires six minimum RTTs after the last sample.

For example, qualifying Cruise rounds with 4% and 3% loss give a 3%
baseline. Assuming the other checks pass, a probe with 2.5% loss ends Up
and keeps the limit. A probe with 3.5% loss also ends Up and follows the
normal BBRv3 limit adjustment.

### Safeguards and limitations

The low-queue check requires a minimum RTT measurement at most 15 seconds
old, an RTT below 1.2 times that minimum, and volume at most 1.15 times the
estimated bandwidth-delay product. ECN and persistent congestion retain
their normal response. Loss tolerance can delay the response to real congestion.

Startup is unchanged. An early loss exit can set a low long-term limit.
The guard can prevent further cuts but adds no recovery step to raise it.

## Patch series

- [0001-port-to-quinn-congestions.patch](0001-port-to-quinn-congestions.patch) (imports, ACK adapter for tests, metrics)
- [0002-loss-exemption-and-probe-attribution.patch](0002-loss-exemption-and-probe-attribution.patch)
  adds the optional `Bbr3Config` switches `lfn_loss_exemption` (V1) and
  `probe_loss_attribution` (V2). Both default to off.
- [0003-bbr3-lfn.patch](0003-bbr3-lfn.patch) enables both switches for
  `Bbr3Lfn` and adds the background loss check (V3), deferred bound
  initialization (V7) and [regression tests](../../src/bbr3/test/lfn_tests.rs).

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
