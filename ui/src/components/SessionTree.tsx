import { GitBranch } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Dot, Meter, Skeleton } from "@/components/ui/misc";
import { useCall } from "@/hooks/api";
import {
  fmtDuration,
  fmtMoney,
  fmtPercent,
  fmtTokens,
  shortModel,
} from "@/lib/format";
import { slotVar } from "@/lib/colors";
import { GradeBadge, Penalties } from "@/pages/Efficiency";
import type { SessionTree as Tree } from "@/bindings/SessionTree";
import type { AgentNode } from "@/bindings/AgentNode";

/** Children of a node, in start order. */
function childrenOf(nodes: AgentNode[], id: string) {
  return nodes.filter(
    (n) => n.id !== "" && (n.parent ?? "") === id && n.id !== id,
  );
}

function Node({
  n,
  nodes,
  depth,
  max,
}: {
  n: AgentNode;
  nodes: AgentNode[];
  depth: number;
  max: number;
}) {
  const { t } = useTranslation();
  const kids = childrenOf(nodes, n.id);
  const label =
    n.id === ""
      ? t("eff.tree.main")
      : n.id === "subagents"
        ? t("eff.tree.unsplit")
        : (n.kind ?? t("eff.tree.subagent"));
  const color = n.id === "" ? "var(--accent)" : slotVar(1);
  return (
    <div style={{ marginLeft: depth * 16 }} data-testid="tree-node">
      <div className="py-1.5 text-xs">
        <div className="flex items-center gap-2">
          {depth > 0 && <span className="text-fg-3">└</span>}
          <Dot color={color} />
          <span className="font-medium text-fg">{label}</span>
          {n.id !== "" && n.id !== "subagents" && (
            <span className="font-mono text-[10px] text-fg-3">
              {n.id.slice(-8)}
            </span>
          )}
          <span className="min-w-0 flex-1 truncate text-[11px] text-fg-3">
            {n.model ? shortModel(n.model) : ""} ·{" "}
            {t("eff.tree.requests", { count: Number(n.requests) })} ·{" "}
            {fmtTokens(Number(n.tokens))} ·{" "}
            {fmtDuration(Number(n.endTs) - Number(n.startTs))}
          </span>
          <span className="tabular w-16 shrink-0 text-right font-medium">
            {fmtMoney(n.cost)}
          </span>
        </div>
        <Meter fraction={n.cost / max} color={color} className="mt-1 h-1" />
      </div>
      {kids.map((k) => (
        <Node key={k.id} n={k} nodes={nodes} depth={depth + 1} max={max} />
      ))}
    </div>
  );
}

/** The session's grade and its agent tree: the main agent and the subagents it started. */
export function SessionHealthTab({
  source,
  sessionId,
}: {
  source: string;
  sessionId: string;
}) {
  const { t } = useTranslation();
  const q = useCall<Tree>("session_tree", { source, sessionId });
  const tree = q.data;
  if (!tree) return <Skeleton className="h-40" />;
  const max = Math.max(1e-9, ...tree.nodes.map((n) => n.cost));
  const main = tree.nodes.find((n) => n.id === "");
  // Nodes whose parent is neither the main agent nor a known subagent hang under the main agent too.
  const orphans = tree.nodes.filter(
    (n) =>
      n.id !== "" &&
      (n.parent ?? "") !== "" &&
      !tree.nodes.some((p) => p.id === n.parent),
  );
  const total = tree.mainCost + tree.subCost;
  return (
    <div className="space-y-4" data-testid="session-health">
      <Card initial={false} className="p-4">
        <div className="flex items-center gap-3">
          <span className="text-[13px] font-medium">
            {t("eff.health.session")}
          </span>
          {tree.health ? (
            <GradeBadge
              grade={tree.health.grade}
              score={Number(tree.health.score)}
            />
          ) : (
            <span className="text-[11px] text-fg-3">
              {t("eff.health.tooShort")}
            </span>
          )}
        </div>
        {tree.health && (
          <div className="mt-2">
            <Penalties h={tree.health} />
          </div>
        )}
      </Card>
      <Card initial={false} className="p-1">
        <CardHeader
          title={t("eff.tree.title")}
          subtitle={
            total > 0
              ? t("eff.tree.split", {
                  sub: fmtPercent(tree.subCost / total),
                  cost: fmtMoney(tree.subCost),
                })
              : undefined
          }
          right={<GitBranch size={14} className="text-fg-3" />}
          className="px-3 pt-2"
        />
        <div className="px-3 pb-3 pt-1">
          {main && <Node n={main} nodes={tree.nodes} depth={0} max={max} />}
          {(main
            ? orphans
            : tree.nodes.filter(
                (n) =>
                  n.id !== "" &&
                  !tree.nodes.some((p) => p.id === n.parent && p.id !== n.id),
              )
          ).map((n) => (
            <Node key={n.id} n={n} nodes={tree.nodes} depth={1} max={max} />
          ))}
          {!tree.split && tree.subCost === 0 && (
            <p className="pt-2 text-[11px] text-fg-3">{t("eff.tree.none")}</p>
          )}
          {!tree.split && tree.subCost > 0 && (
            <p className="pt-2 text-[11px] text-fg-3">
              {t("eff.tree.notSplit")}
            </p>
          )}
        </div>
      </Card>
    </div>
  );
}
