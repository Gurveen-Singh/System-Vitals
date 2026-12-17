//! Power source, plan, Windows power mode and battery wear: data and rules.
//! Collection from Windows lives in `power_collect.rs`.
use crate::engine::{Thresholds, confidence, fix, frac};
use crate::model::*;
use serde::{Deserialize, Serialize};

/// The classic power plan (Control Panel > Power Options).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum PowerPlan {
    PowerSaver,
    Balanced,
    HighPerformance,
    UltimatePerformance,
    /// A manufacturer's or a custom plan.
    Other,
    Unknown,
}

/// The power mode slider (Settings > System > Power), which Windows applies on top of the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum PowerMode {
    BestPowerEfficiency,
    Balanced,
    BestPerformance,
    Other,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PowerState {
    /// `None` when Windows does not know.
    pub on_battery: Option<bool>,
    pub has_battery: bool,
    /// Charge, 0-100; `None` without a battery or when unknown.
    pub battery_percent: Option<f64>,
    pub battery_saver: bool,
    pub plan: PowerPlan,
    /// The mode for the current power source.
    pub mode: PowerMode,
}

/// Capacity figures from the battery itself, in mWh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct BatteryHealth {
    pub design_mwh: u32,
    pub full_charge_mwh: u32,
    /// `None` when the battery does not report it.
    pub cycle_count: Option<u32>,
}

impl BatteryHealth {
    /// Full-charge capacity as a percentage of the design capacity.
    pub fn percent_of_design(&self) -> Option<f64> {
        (self.design_mwh > 0).then(|| self.full_charge_mwh as f64 * 100.0 / self.design_mwh as f64)
    }
}

pub fn plan_from_guid(guid: &str) -> PowerPlan {
    match guid.to_ascii_lowercase().trim_matches(['{', '}']) {
        "a1841308-3541-4fab-bc81-f71556f20b4a" => PowerPlan::PowerSaver,
        "381b4222-f694-41f0-9685-ff5bb260df2e" => PowerPlan::Balanced,
        "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c" => PowerPlan::HighPerformance,
        "e9a42b02-d5df-448d-aa00-03f14749eb61" => PowerPlan::UltimatePerformance,
        "" => PowerPlan::Unknown,
        _ => PowerPlan::Other,
    }
}

pub fn mode_from_guid(guid: &str) -> PowerMode {
    match guid.to_ascii_lowercase().trim_matches(['{', '}']) {
        "961cc777-2547-4f9d-8174-7d86181b8a7a" => PowerMode::BestPowerEfficiency,
        "00000000-0000-0000-0000-000000000000" => PowerMode::Balanced,
        "ded574b5-45a0-4f42-8737-46345c09c238" => PowerMode::BestPerformance,
        "" => PowerMode::Unknown,
        _ => PowerMode::Other,
    }
}

/// What, if anything, is holding performance back while plugged in.
fn limit_while_plugged_in(p: &PowerState) -> Option<&'static str> {
    if p.on_battery != Some(false) {
        return None;
    }
    if p.battery_saver {
        Some("battery saver is on")
    } else if p.plan == PowerPlan::PowerSaver {
        Some("the Power saver plan is active")
    } else if p.mode == PowerMode::BestPowerEfficiency {
        Some("the power mode is \"Best power efficiency\"")
    } else {
        None
    }
}

/// Battery wear below these levels of design capacity.
const WORN_PERCENT: f64 = 70.0;
const BADLY_WORN_PERCENT: f64 = 50.0;

/// Power settings that hold back performance while plugged in, judged over the analysis window.
pub fn findings(w: &[Sample], t: &Thresholds) -> Vec<Finding> {
    let mut out = Vec::new();
    let Some((f, c)) = frac(w, |s| s.power.map(|p| limit_while_plugged_in(&p).is_some())) else {
        return out;
    };
    if c < t.min_samples || f < t.sustained_fraction {
        return out;
    }
    let reason = w
        .iter()
        .rev()
        .find_map(|s| s.power.as_ref().and_then(limit_while_plugged_in))
        .unwrap_or("a power-saving setting is on");
    let busy = frac(w, |s| Some(s.cpu_percent > t.cpu_high_percent))
        .is_some_and(|(x, _)| x >= t.sustained_fraction);
    let slow_clock = frac(w, |s| {
        s.cpu_freq_percent
            .value()
            .map(|v| v < t.cpu_throttle_freq_percent)
    })
    .is_some_and(|(x, _)| x >= t.sustained_fraction);
    let mut evidence = vec![format!(
        "Plugged in, and {reason}, in {:.0}% of {c} samples",
        f * 100.0
    )];
    let clocks: Vec<f64> = w
        .iter()
        .filter_map(|s| s.cpu_freq_percent.value())
        .collect();
    if !clocks.is_empty() {
        evidence.push(format!(
            "CPU clock averaged {:.0}% of nominal",
            clocks.iter().sum::<f64>() / clocks.len() as f64
        ));
    }
    if busy {
        evidence.push(format!(
            "CPU above {:.0}% for most of the window",
            t.cpu_high_percent
        ));
    }
    let held_back = busy || slow_clock;
    out.push(Finding {
        id: "POWER-LIMITED-001".into(),
        category: Category::Power,
        title: "Power settings limit performance while plugged in".into(),
        description: format!(
            "The computer is on mains power, but {reason}. Windows then favours battery life over speed."
        ),
        evidence,
        hypothesis: if held_back {
            "The power setting is keeping clocks or boost low while there is work to do.".into()
        } else {
            "No heavy load right now, but tasks will run slower than this computer can manage.".into()
        },
        alternatives: vec![
            "A deliberate choice for quiet or cool running".into(),
            "Thermal limiting, if clocks stay low after changing the setting".into(),
        ],
        confidence: confidence(f, c, t.min_samples) * if held_back { 1.0 } else { 0.8 },
        severity: if held_back {
            Severity::Moderate
        } else {
            Severity::Low
        },
        affected_processes: vec![],
        fixes: vec![fix(
            FixClass::Safe,
            "In Settings > System > Power & battery, set Power mode to Balanced or Best performance (or turn battery saver off) while plugged in",
            "More power use, heat and fan noise",
            false,
            false,
            true,
        )],
        estimated_impact: "Higher clocks under load; not measured before the change".into(),
        verification: "This finding clears, and the clock under load rises, over a similar window".into(),
    });
    out
}

/// A battery that holds much less than it was designed to.
pub fn battery_findings(b: &BatteryHealth) -> Vec<Finding> {
    let Some(pct) = b.percent_of_design() else {
        return vec![];
    };
    if pct >= WORN_PERCENT {
        return vec![];
    }
    let mut evidence = vec![format!(
        "Full charge {} mWh against a design capacity of {} mWh ({pct:.0}%)",
        b.full_charge_mwh, b.design_mwh
    )];
    if let Some(n) = b.cycle_count {
        evidence.push(format!("{n} charge cycles"));
    }
    vec![Finding {
        id: "BATTERY-WEAR-001".into(),
        category: Category::Power,
        title: format!("Battery holds {pct:.0}% of its original capacity"),
        description: "The battery has worn: it runs for proportionally less time on a full charge."
            .into(),
        evidence,
        hypothesis:
            "Normal ageing of a lithium battery; heat and long periods at full charge speed it up."
                .into(),
        alternatives: vec![
            "The battery's own capacity estimate can be off until a full charge and discharge"
                .into(),
        ],
        confidence: 0.85,
        // Wear shortens battery life, not speed, so it weighs little in the health score.
        severity: if pct < BADLY_WORN_PERCENT {
            Severity::Low
        } else {
            Severity::Informational
        },
        affected_processes: vec![],
        fixes: vec![fix(
            FixClass::Hardware,
            "Replace the battery if battery life matters; the manufacturer's battery-care setting can slow further wear",
            "Opening the laptop may void the warranty",
            false,
            false,
            true,
        )],
        estimated_impact: "Battery life only; speed on mains power is not affected by wear".into(),
        verification: "Full-charge capacity close to design capacity after replacement".into(),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::base;

    fn plugged(mode: PowerMode) -> PowerState {
        PowerState {
            on_battery: Some(false),
            has_battery: true,
            battery_percent: Some(100.0),
            battery_saver: false,
            plan: PowerPlan::Balanced,
            mode,
        }
    }

    fn window(n: i64, p: Option<PowerState>, cpu: f64) -> Vec<Sample> {
        (0..n)
            .map(|i| {
                let mut s = base(i);
                s.power = p;
                s.cpu_percent = cpu;
                s
            })
            .collect()
    }

    #[test]
    fn guids_map_to_plans_and_modes() {
        assert_eq!(
            plan_from_guid("381B4222-F694-41F0-9685-FF5BB260DF2E"),
            PowerPlan::Balanced
        );
        assert_eq!(
            plan_from_guid("{a1841308-3541-4fab-bc81-f71556f20b4a}"),
            PowerPlan::PowerSaver
        );
        assert_eq!(
            plan_from_guid("12345678-0000-0000-0000-000000000000"),
            PowerPlan::Other
        );
        assert_eq!(
            mode_from_guid("961cc777-2547-4f9d-8174-7d86181b8a7a"),
            PowerMode::BestPowerEfficiency
        );
        assert_eq!(
            mode_from_guid("00000000-0000-0000-0000-000000000000"),
            PowerMode::Balanced
        );
        assert_eq!(mode_from_guid(""), PowerMode::Unknown);
    }

    #[test]
    fn efficiency_mode_while_plugged_in_is_reported_once_sustained() {
        let t = Thresholds::default();
        let w = window(
            t.min_samples as i64 + 5,
            Some(plugged(PowerMode::BestPowerEfficiency)),
            10.0,
        );
        let f = findings(&w, &t);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].id, "POWER-LIMITED-001");
        // Idle: a lower severity than when it holds back real work.
        assert_eq!(f[0].severity, Severity::Low);
        let busy = window(
            t.min_samples as i64 + 5,
            Some(plugged(PowerMode::BestPowerEfficiency)),
            95.0,
        );
        assert_eq!(findings(&busy, &t)[0].severity, Severity::Moderate);
    }

    #[test]
    fn nothing_on_battery_with_normal_settings_or_without_data() {
        let t = Thresholds::default();
        let n = t.min_samples as i64 + 5;
        let mut on_battery = plugged(PowerMode::BestPowerEfficiency);
        on_battery.on_battery = Some(true);
        assert!(findings(&window(n, Some(on_battery), 95.0), &t).is_empty());
        assert!(findings(&window(n, Some(plugged(PowerMode::Balanced)), 95.0), &t).is_empty());
        // Samples saved before power was collected: no data, no finding.
        assert!(findings(&window(n, None, 95.0), &t).is_empty());
        // Too few samples to call it sustained.
        assert!(
            findings(
                &window(3, Some(plugged(PowerMode::BestPowerEfficiency)), 95.0),
                &t
            )
            .is_empty()
        );
    }

    #[test]
    fn battery_saver_and_power_saver_plan_count_as_limits() {
        let mut p = plugged(PowerMode::Balanced);
        p.battery_saver = true;
        assert_eq!(limit_while_plugged_in(&p), Some("battery saver is on"));
        let mut p = plugged(PowerMode::Balanced);
        p.plan = PowerPlan::PowerSaver;
        assert!(limit_while_plugged_in(&p).is_some());
        let mut p = plugged(PowerMode::BestPowerEfficiency);
        p.on_battery = None;
        assert_eq!(limit_while_plugged_in(&p), None);
    }

    #[test]
    fn battery_wear_is_graded_by_capacity_left() {
        let worn = |full| BatteryHealth {
            design_mwh: 48_944,
            full_charge_mwh: full,
            cycle_count: None,
        };
        // This machine's figures on 2026-12-17: 48 %.
        let f = battery_findings(&worn(23_682));
        assert_eq!(f[0].severity, Severity::Low);
        assert!(f[0].title.contains("48%"));
        assert_eq!(
            battery_findings(&worn(30_000))[0].severity,
            Severity::Informational
        );
        assert!(battery_findings(&worn(40_000)).is_empty());
        let no_design = BatteryHealth {
            design_mwh: 0,
            full_charge_mwh: 1,
            cycle_count: None,
        };
        assert!(battery_findings(&no_design).is_empty());
    }
}
