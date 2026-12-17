# Health scoring

Per category: `score = max(0, 100 - sum(penalty(severity) * confidence))` over that category's findings.

| Severity | Penalty |
|---|---|
| Critical | 60 |
| High | 40 |
| Moderate | 20 |
| Low | 8 |
| Informational | 0 |

Overall = `(weighted_mean + worst_category) / 2`, using only categories **that have data**; weights renormalize
over available categories. The worst-category term stops one troubled area being hidden by healthy ones.

| Category | Weight |
|---|---|
| Memory | 0.22 |
| Storage | 0.22 |
| CPU | 0.18 |
| Thermal | 0.12 |
| Stability | 0.10 |
| Startup | 0.08 |
| Background | 0.08 |
| Drivers | 0.05 |
| Power | 0.05 (power settings while plugged in; battery wear counts little, see docs/rules.md) |

A category is `None` (excluded, not zero) when no sensor data exists or fewer than `min_samples` (12) samples were collected.
Missing sensors therefore never reduce the score. Weights are initial engineering judgement, not empirically fitted.

# Analysis window

Saturation rules (CPU, memory pressure, disk) and the category scores use the last 5 minutes by default
(configurable), within one gap-free session. The memory-growth rule uses the whole session, up to 720 samples.
Thresholds are configurable in Settings; the severity penalties and weights are not.

# Confidence

`0.4 + 0.4 * breach_fraction + 0.15 * sample_coverage`, capped at 0.95, then reduced (x0.8-0.85) when the hypothesis has
plausible alternatives or a corroborating signal is missing.
