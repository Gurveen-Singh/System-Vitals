import type { ProcessInfo } from "./api/types";

export interface TreeRow {
  proc: ProcessInfo;
  depth: number;
  childCount: number;
}

/**
 * The real parent of a process, if it is still running. Windows keeps the parent id after the
 * parent exits and may reuse it, so a "parent" younger than its child is someone else.
 */
export function parentOf(p: ProcessInfo, byPid: Map<number, ProcessInfo>): ProcessInfo | undefined {
  if (p.parentPid === null || p.parentPid === p.pid) return undefined;
  const parent = byPid.get(p.parentPid);
  return parent && parent.uptimeSecs >= p.uptimeSecs ? parent : undefined;
}

/**
 * Flattens processes into display order: siblings sorted by `compare`, children after parents.
 * With a `matches` filter, matching processes are shown together with their ancestors.
 */
export function buildTree(
  procs: ProcessInfo[],
  compare: (a: ProcessInfo, b: ProcessInfo) => number,
  collapsed: ReadonlySet<number> = new Set(),
  matches?: (p: ProcessInfo) => boolean,
): TreeRow[] {
  const byPid = new Map(procs.map((p) => [p.pid, p]));

  let visible: Set<number> | undefined;
  if (matches) {
    visible = new Set();
    for (const p of procs.filter(matches)) {
      for (let cur: ProcessInfo | undefined = p; cur && !visible.has(cur.pid); cur = parentOf(cur, byPid)) {
        visible.add(cur.pid);
      }
    }
  }

  const children = new Map<number, ProcessInfo[]>();
  const roots: ProcessInfo[] = [];
  for (const p of procs) {
    if (visible && !visible.has(p.pid)) continue;
    const parent = parentOf(p, byPid);
    if (!parent) roots.push(p);
    else children.set(parent.pid, [...(children.get(parent.pid) ?? []), p]);
  }

  const rows: TreeRow[] = [];
  const seen = new Set<number>();
  const visit = (p: ProcessInfo, depth: number, hidden: boolean) => {
    if (seen.has(p.pid)) return;
    seen.add(p.pid);
    const kids = [...(children.get(p.pid) ?? [])].sort(compare);
    if (!hidden) rows.push({ proc: p, depth, childCount: kids.length });
    // A filter overrides collapsing so that matches are never hidden.
    const hideKids = hidden || (!matches && collapsed.has(p.pid));
    for (const k of kids) visit(k, depth + 1, hideKids);
  };
  for (const r of [...roots].sort(compare)) visit(r, 0, false);
  // Processes with equal ages can name each other as parent; keep them listed.
  for (const p of procs) {
    if (!seen.has(p.pid) && (!visible || visible.has(p.pid))) visit(p, 0, false);
  }
  return rows;
}
