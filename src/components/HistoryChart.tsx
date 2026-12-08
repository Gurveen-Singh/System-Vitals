import { memo } from "react";
import { CartesianGrid, Line, LineChart, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import type { HistoryPoint } from "../api/types";
import { timeFormatter, toChartRows } from "../historySeries";

const tick = { fill: "#94a3b8", fontSize: 11 };

// Memoized: the Dashboard re-renders on every live sample, the history changes less often.
function HistoryChart({ points }: { points: HistoryPoint[] }) {
  const { rows, gaps } = toChartRows(points);
  const format = timeFormatter(points);
  return (
    <>
      <div className="h-56">
        <ResponsiveContainer>
          <LineChart data={rows}>
            <CartesianGrid stroke="#1e293b" />
            <XAxis dataKey="tsMs" tickFormatter={format} tick={tick} minTickGap={40} />
            <YAxis domain={[0, 100]} tick={tick} />
            <Tooltip
              contentStyle={{ background: "#0f172a", border: "1px solid #334155" }}
              labelFormatter={(v) => format(Number(v))}
              formatter={(v) => Number(v).toFixed(1)}
            />
            {gaps.map((g) => (
              <ReferenceLine key={g} x={g} stroke="#64748b" strokeDasharray="4 4" />
            ))}
            <Line type="monotone" dataKey="cpu" name="CPU %" stroke="#38bdf8" dot={false} isAnimationActive={false} />
            <Line type="monotone" dataKey="mem" name="Memory %" stroke="#a78bfa" dot={false} isAnimationActive={false} />
          </LineChart>
        </ResponsiveContainer>
      </div>
      <p className="mt-1 text-xs text-slate-500">
        <span className="text-sky-400">CPU</span> · <span className="text-violet-400">Memory in use</span>. Spaced by sample, not to time scale.
        {gaps.length > 0 && " Dashed lines mark periods with no data."}
      </p>
    </>
  );
}

export default memo(HistoryChart);
