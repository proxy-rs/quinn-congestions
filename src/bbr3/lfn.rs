use std::sync::Arc;

use super::{
	Bbr3, Bbr3Config, BbrRateSample, BbrState, Controller, ControllerFactory, Duration, Instant, LOSS_THRESH, ProbeBwSubstate,
};

/// BBRv3 for long fat networks with background packet loss.
///
/// Preserves existing bounds under low queueing. Can delay the response to
/// real congestion. Select this controller with [Bbr3LfnConfig].
pub type Bbr3Lfn = Bbr3<true>;

/// Factory for [Bbr3Lfn]. Uses the same initial window as [Bbr3Config].
///
/// ```
/// use std::sync::Arc;
///
/// use quinn_congestions::bbr3::Bbr3LfnConfig;
///
/// let mut transport = quinn::TransportConfig::default();
/// transport.congestion_controller_factory(Arc::new(Bbr3LfnConfig::default()));
/// ```
#[derive(Clone, Debug, Default)]
pub struct Bbr3LfnConfig(Bbr3Config);

impl Bbr3LfnConfig {
	/// Set the initial congestion window in bytes.
	pub fn initial_window(&mut self, bytes: u64) -> &mut Self {
		self.0.initial_window(bytes);
		self
	}
}

impl ControllerFactory for Bbr3LfnConfig {
	fn build(self: Arc<Self>, _now: Instant, current_mtu: u16) -> Box<dyn Controller> {
		Box::new(Bbr3Lfn::from_config(&self.0, current_mtu))
	}
}

/// Loss declared between consecutive Cruise round boundaries. The first
/// boundary starts sampling, so a partial round on entry cannot qualify.
#[derive(Debug, Clone, Default)]
pub(super) struct CruiseLoss {
	snapshot: Option<(Instant, u64, u64)>,
	rates:    [f64; 2],
}

impl CruiseLoss {
	pub(super) fn observe(&mut self, now: Instant, delivered: u64, lost: u64, smss: u64, low_queue: bool) {
		let Some((_, prev_delivered, prev_lost)) = self.snapshot.replace((now, delivered, lost)) else {
			return;
		};
		let losses = lost.saturating_sub(prev_lost);
		let total = delivered.saturating_sub(prev_delivered).saturating_add(losses);

		// One burst, a small sample or a queued round cannot qualify.
		let rate = if low_queue && total >= 64 * smss {
			losses as f64 / total as f64
		} else {
			0.0
		};
		self.rates = [self.rates[1], if rate <= 0.20 { rate } else { 0.0 }];
	}

	pub(super) fn baseline(&self, now: Instant, min_rtt: Duration) -> f64 {
		let Some((stamp, ..)) = self.snapshot else { return 0.0 };
		if now.saturating_duration_since(stamp) > min_rtt.saturating_mul(6) {
			return 0.0;
		}
		self.rates[0].min(self.rates[1])
	}
}

impl<const LFN: bool> Bbr3<LFN> {
	pub(super) fn keep_probe_limit(&self, now: Instant, rs: &BbrRateSample) -> bool {
		let baseline = self.cruise_loss.baseline(now, self.min_rtt);
		self.state == BbrState::ProbeBw(ProbeBwSubstate::Up)
			&& self.inflight_longterm != u64::MAX
			&& !rs.is_app_limited
			&& baseline > LOSS_THRESH
			&& rs.lost as f64 <= rs.tx_in_flight as f64 * baseline
			&& self.lfn_low_queue(now, self.inflight_latest.max(rs.tx_in_flight))
	}
}
