import { memo } from "react";
import { CartesianGrid, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import type { TrendRow } from "../trendSeries";

const tick = { fill: "#94a3b8", fontSize: 11 };
const number = (v: unknown) => (v === null || v === undefined ? "no data" : Number(v).toFixed(1));

/** One range of saved history. `format` is made once per range (chart callbacks run for every point). */
function TrendChart({ rows, format, from, to }: { rows: TrendRow[]; format: (tsMs: number) => string; from: number; to: number }) {
  return (
    <div className="h-72">
      <ResponsiveContainer>
        <LineChart data={rows}>
          <CartesianGrid stroke="#1e293b" />
          <XAxis dataKey="tsMs" type="number" scale="time" domain={[from, to]} tickFormatter={format} tick={tick} minTickGap={50} />
          <YAxis domain={[0, 100]} tick={tick} unit="%" />
          <Tooltip
            contentStyle={{ background: "#0f172a", border: "1px solid #334155" }}
            labelFormatter={(v) => format(Number(v))}
            formatter={number}
          />
          <Line type="monotone" dataKey="cpuMax" name="CPU peak" stroke="#38bdf8" strokeOpacity={0.35} dot={false} isAnimationActive={false} />
          <Line type="monotone" dataKey="cpu" name="CPU average" stroke="#38bdf8" dot={false} isAnimationActive={false} />
          <Line type="monotone" dataKey="mem" name="Memory in use" stroke="#a78bfa" dot={false} isAnimationActive={false} />
          <Line type="monotone" dataKey="disk" name="Disk active" stroke="#f59e0b" dot={false} isAnimationActive={false} />
          <Line type="monotone" dataKey="gpu" name="GPU" stroke="#34d399" dot={false} isAnimationActive={false} />
        </LineChart>
      </ResponsiveContainer>
    </div>
  );
}

export default memo(TrendChart);
