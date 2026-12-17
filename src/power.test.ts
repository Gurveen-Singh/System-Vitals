import { expect, it } from "vitest";
import { powerSummary } from "./power";

it("describes source, charge, plan, mode and wear", () => {
  expect(
    powerSummary(
      { onBattery: false, hasBattery: true, batteryPercent: 100, batterySaver: false, plan: "balanced", mode: "bestPowerEfficiency" },
      { designMwh: 48944, fullChargeMwh: 23682, cycleCount: null },
    ),
  ).toEqual([
    "Plugged in",
    "Battery 100%",
    "Plan: Balanced",
    "Power mode: Best power efficiency",
    "Battery holds 48% of design capacity",
  ]);
});

it("says what is unknown instead of guessing", () => {
  expect(powerSummary(null, null)).toEqual(["Power information not available"]);
  expect(
    powerSummary(
      { onBattery: null, hasBattery: false, batteryPercent: null, batterySaver: false, plan: "other", mode: "unknown" },
      null,
    ),
  ).toEqual(["Power source unknown", "Plan: Manufacturer or custom plan"]);
});
