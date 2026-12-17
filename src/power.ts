import type { BatteryHealth, PowerMode, PowerPlan, PowerState } from "./api/types";

const PLAN: Record<PowerPlan, string> = {
  powerSaver: "Power saver",
  balanced: "Balanced",
  highPerformance: "High performance",
  ultimatePerformance: "Ultimate performance",
  other: "Manufacturer or custom plan",
  unknown: "Unknown plan",
};

const MODE: Record<PowerMode, string> = {
  bestPowerEfficiency: "Best power efficiency",
  balanced: "Balanced",
  bestPerformance: "Best performance",
  other: "Other",
  unknown: "Unknown",
};

/** Short phrases describing the power situation, in display order. */
export function powerSummary(p: PowerState | null | undefined, battery: BatteryHealth | null | undefined): string[] {
  if (!p) return ["Power information not available"];
  const parts = [p.onBattery === null ? "Power source unknown" : p.onBattery ? "On battery" : "Plugged in"];
  if (p.hasBattery && p.batteryPercent !== null) parts.push(`Battery ${Math.round(p.batteryPercent)}%`);
  if (p.batterySaver) parts.push("Battery saver on");
  parts.push(`Plan: ${PLAN[p.plan]}`);
  if (p.mode !== "unknown") parts.push(`Power mode: ${MODE[p.mode]}`);
  if (battery && battery.designMwh > 0) {
    parts.push(`Battery holds ${Math.round((battery.fullChargeMwh * 100) / battery.designMwh)}% of design capacity`);
  }
  return parts;
}
