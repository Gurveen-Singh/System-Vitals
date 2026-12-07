# Health scoring

Per category: `score = max(0, 100 - sum(penalty(severity) * confidence))` over that category's findings.

| Severity | Penalty |
|---|---|
| Critical | 60 |
| High | 40 |
| Moderate | 20 |
| Low | 8 |
| Informational | 0 |

Overall = weighted mean of category scores **that have data**; weights renormalize over available categories.

| Category | Weight |
|---|---|
| Memory | 0.22 |
| Storage | 0.22 |
| CPU | 0.18 |
| Thermal | 0.12 |
| Stability | 0.10 |
| Startup | 0.08 |
| Background | 0.08 |
| Drivers, Power | 0 (collectors not yet implemented) |

A category is `None` (excluded, not zero) when no sensor data exists or fewer than `min_samples` (12) samples were collected.
Missing sensors therefore never reduce the score. Weights are initial engineering judgement, not empirically fitted.

# Confidence

`0.4 + 0.4 * breach_fraction + 0.15 * sample_coverage`, capped at 0.95, then reduced (x0.8-0.85) when the hypothesis has
plausible alternatives or a corroborating signal is missing.
