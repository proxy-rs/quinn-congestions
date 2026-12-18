use super::*;

#[test]
fn startup_uses_the_original_high_loss_exit_and_limit() {
	let mut config = Bbr3Config::default();
	config.initial_window(300 * 1200);
	let mut sim = Simulator::<true>::new(config, 1200, 12e6, 10 * MS);
	sim.round(0, 100, 10 * MS);
	sim.send(11 * MS, 250);
	for pn in (100..124).step_by(3) {
		sim.lose(20 * MS, pn);
	}
	sim.ack(21 * MS, (100..200).filter(|&pn| pn >= 124 || (pn - 100) % 3 != 0), false);
	assert_eq!(sim.bbr.state, BbrState::Drain);
	assert_eq!(sim.bbr.inflight_longterm, 100 * sim.mss);
}

#[test]
fn lfn_factory_is_distinct_and_respects_the_initial_window() {
	let mut config = Bbr3LfnConfig::default();
	config.initial_window(1 << 20);
	let controller = Arc::new(config).build(Instant::now(), 1200);
	assert_eq!(controller.initial_window(), 1 << 20);
	assert!(controller.clone_box().into_any().is::<Bbr3Lfn>());
	let lfn = controller.into_any().downcast::<Bbr3Lfn>().unwrap();
	assert!(lfn.lfn_loss_exemption && lfn.probe_loss_attribution);
	let stock = Arc::new(Bbr3Config::default()).build(Instant::now(), 1200);
	let stock = stock.into_any().downcast::<Bbr3>().unwrap();
	assert!(!stock.lfn_loss_exemption && !stock.probe_loss_attribution);
}

fn probe_after_cruise(losses: [u64; 2]) -> Simulator<true> {
	let mut sim = Simulator::<true>::new(Bbr3Config::default(), 1200, 12e6, 10 * MS);
	sim.round(0, 100, 10 * MS);
	sim.bbr.full_bw_reached = true;
	sim.bbr.start_probe_bw_down(sim.at(10 * MS));
	sim.bbr.start_probe_bw_cruise();
	sim.round(11 * MS, 100, 10 * MS);
	for (i, lost) in losses.into_iter().enumerate() {
		let t = 22 + 11 * i as u64;
		let first = sim.pn;
		sim.send(t * MS, 100);
		for pn in first..first + lost {
			sim.lose((t + 9) * MS, pn);
		}
		sim.ack((t + 10) * MS, first + lost..first + 100, false);
	}
	assert_eq!(sim.bbr.state, BbrState::ProbeBw(ProbeBwSubstate::Cruise));
	sim.bbr.inflight_longterm = 140 * sim.mss;
	sim.bbr.start_probe_bw_refill();
	sim.bbr.round_start = true;
	sim.bbr
		.update_probe_bw_cycle_phase(0, sim.at((22 + 11 * losses.len() as u64) * MS));
	assert!(sim.bbr.bw_probe_samples);
	sim
}

#[test]
fn probe_loss_guard_still_aborts_up_and_recovers() {
	for (losses, keep) in [([8, 10], true), ([0, 8], false), ([8, 2], false), ([21, 8], false)] {
		let mut sim = probe_after_cruise(losses);
		let prior = sim.bbr.inflight_longterm;
		let first = sim.pn;
		sim.send(45 * MS, 100);
		for pn in first + 97..first + 100 {
			sim.lose(55 * MS, pn);
		}
		assert_eq!(sim.bbr.state, BbrState::ProbeBw(ProbeBwSubstate::Down));
		assert!(sim.bbr.in_recovery && sim.bbr.prev_probe_too_high);
		assert!(!sim.bbr.bw_probe_samples);
		assert_eq!(sim.bbr.inflight_longterm == prior, keep, "{losses:?}");
		assert_eq!(sim.bbr.cruise_loss.baseline(sim.at(55 * MS), sim.bbr.min_rtt), 0.0);
	}
}

#[test]
fn probe_loss_guard_requires_two_complete_low_queue_rounds() {
	let mut history = CruiseLoss::default();
	let start = Instant::now();
	let rtt = Duration::from_millis(10);
	let mut delivered = 0;
	let mut lost = 0;
	for (i, (size, low_queue, eligible)) in [
		(64, true, false), // First boundary
		(64, true, false),
		(63, true, false), // Too small
		(64, true, false),
		(64, true, true),
		(64, false, false),
		(64, true, false),
		(64, true, true),
	]
	.into_iter()
	.enumerate()
	{
		let now = start + rtt * i as u32;
		delivered += (size - 4) * 1200;
		lost += 4 * 1200;
		history.observe(now, delivered, lost, 1200, low_queue);
		assert_eq!(history.baseline(now, rtt) > LOSS_THRESH, eligible);
	}
}

#[test]
fn probe_loss_guard_rejects_stale_or_excessive_samples() {
	let sim = probe_after_cruise([8, 10]);
	let now = sim.at(55 * MS);
	let mut bbr = sim.bbr;
	let mut rs = bbr.rs.unwrap();
	rs.tx_in_flight = 100 * bbr.smss;
	rs.lost = 8 * bbr.smss;
	assert!(bbr.keep_probe_limit(now, &rs));
	rs.is_app_limited = true;
	assert!(!bbr.keep_probe_limit(now, &rs));
	rs.is_app_limited = false;
	assert!(!bbr.keep_probe_limit(now + Duration::from_millis(60), &rs));
	rs.lost += 1;
	assert!(!bbr.keep_probe_limit(now, &rs));
	rs.lost -= 1;
	rs.tx_in_flight = 116 * bbr.smss;
	assert!(!bbr.keep_probe_limit(now, &rs));
	rs.tx_in_flight = 100 * bbr.smss;
	bbr.rs.as_mut().unwrap().rtt = Duration::from_millis(12);
	assert!(!bbr.keep_probe_limit(now, &rs));
	bbr.rs.as_mut().unwrap().rtt = Duration::from_millis(10);
	bbr.inflight_longterm = u64::MAX;
	assert!(!bbr.keep_probe_limit(now, &rs));
}

#[test]
fn probe_loss_guard_forgets_history_on_explicit_congestion_and_undo() {
	let sim = probe_after_cruise([8, 10]);
	let now = sim.at(55 * MS);
	for (persistent, ecn) in [(false, true), (true, false), (false, false)] {
		let mut bbr = sim.bbr.clone();
		if persistent || ecn {
			bbr.on_congestion_event(now, now, persistent, ecn, 0, sim.pn, SpaceId::Data);
		} else {
			bbr.on_spurious_congestion_event();
		}
		assert_eq!(bbr.cruise_loss.baseline(now, bbr.min_rtt), 0.0);
	}
}

#[test]
fn exempt_round_skips_initialization_and_preserves_existing_cuts() {
	let mut sim = Simulator::<true>::new(Bbr3Config::default(), 1200, 1e6, 10 * MS);
	sim.round(0, 10, 10 * MS);
	let now = sim.at(10 * MS);
	let bbr = &mut sim.bbr;
	bbr.start_probe_bw_down(now);
	bbr.loss_in_round = true;
	bbr.inflight_latest = 0;
	bbr.bw_latest = 0.0;
	let cut = ((bbr.cwnd as f64 * BETA) as u64, bbr.max_bw * BETA);
	bbr.adapt_lower_bounds_from_congestion(now);

	assert_eq!(bbr.inflight_shortterm, u64::MAX);
	assert_eq!(bbr.bw_shortterm, f64::INFINITY);
	bbr.explicit_congestion_in_round = true;
	bbr.adapt_lower_bounds_from_congestion(now);
	assert_eq!((bbr.inflight_shortterm, bbr.bw_shortterm), cut);
	bbr.explicit_congestion_in_round = false;
	bbr.start_probe_bw_cruise();
	bbr.adapt_lower_bounds_from_congestion(now);
	assert_eq!((bbr.inflight_shortterm, bbr.bw_shortterm), cut);
}
