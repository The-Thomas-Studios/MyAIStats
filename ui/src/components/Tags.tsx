import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Plus, Tag as TagIcon, Trash2, X } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Popover, Dialog } from "@/components/ui/overlay";
import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/misc";
import { call } from "@/lib/api";
import { useSettings } from "@/hooks/api";
import { cn } from "@/lib/cn";
import { toolName, TOOL_IDS } from "@/lib/tools";
import type { Tag } from "@/bindings/Tag";
import type { TagInfo } from "@/bindings/TagInfo";
import type { TagRule } from "@/bindings/TagRule";
import type { RuleKind } from "@/bindings/RuleKind";
import type { SessionKey } from "@/bindings/SessionKey";

/** Default colours of the built-in tags (series slots, so they follow the theme). */
const BUILTIN_COLORS: Record<string, string> = {
  feature: "var(--s1)",
  bug: "var(--s2)",
  refactor: "var(--s3)",
  experiment: "var(--s4)",
  learning: "var(--s5)",
  docs: "var(--s6)",
};

export function tagLabel(t: TFunction, tag: Tag): string {
  return tag.builtin ? t(`tags.builtin.${tag.name}`) : tag.name;
}

export function tagColor(tag: Tag): string {
  return tag.color ?? BUILTIN_COLORS[tag.name] ?? "var(--s-other)";
}

export function useTags() {
  return useQuery({ queryKey: ["tags"], queryFn: () => call<TagInfo[]>("tags"), staleTime: 30_000 });
}

/** Tag id → tag, for rendering ids from session rows. */
export function useTagMap(): Map<number, Tag> {
  const tags = useTags().data;
  return useMemo(() => new Map((tags ?? []).map((i) => [i.tag.id!, i.tag])), [tags]);
}

/** After any tag change: tags, sessions, filters and every tag-dependent view. */
function useInvalidateTags() {
  const qc = useQueryClient();
  return () => void qc.invalidateQueries();
}

export function useCreateTag() {
  const done = useInvalidateTags();
  return useMutation({
    mutationFn: (tag: Tag) => call<number>("tag_save", { tag }),
    onSuccess: done,
  });
}

export function useTagSessions() {
  const done = useInvalidateTags();
  return useMutation({
    mutationFn: (a: { keys: SessionKey[]; add?: number[]; remove?: number[] }) => call("tag_sessions", a),
    onSuccess: done,
  });
}

export function TagChip({ tag, onRemove, size = "md" }: { tag: Tag; onRemove?: () => void; size?: "sm" | "md" }) {
  const { t } = useTranslation();
  const color = tagColor(tag);
  return (
    <motion.span
      layout
      initial={{ opacity: 0, scale: 0.9 }}
      animate={{ opacity: 1, scale: 1 }}
      className={cn(
        "inline-flex items-center gap-1 rounded-full border border-line-strong bg-surface font-medium text-fg-2",
        size === "sm" ? "h-5 px-1.5 text-[10px]" : "h-6 px-2 text-[11px]",
      )}
    >
      <span className="h-2 w-2 rounded-full" style={{ background: color }} />
      {tagLabel(t, tag)}
      {onRemove && (
        <button onClick={onRemove} aria-label={t("tags.remove")} className="-mr-0.5 rounded-full p-0.5 text-fg-3 hover:text-fg">
          <X size={10} />
        </button>
      )}
    </motion.span>
  );
}

/** Small coloured dots for a row (title lists the names). */
export function TagDots({ ids, map }: { ids: number[]; map: Map<number, Tag> }) {
  const { t } = useTranslation();
  const tags = ids.map((i) => map.get(i)).filter((x): x is Tag => !!x);
  if (tags.length === 0) return null;
  return (
    <span className="ml-1.5 inline-flex items-center gap-0.5 align-middle" title={tags.map((x) => tagLabel(t, x)).join(", ")}>
      {tags.slice(0, 4).map((x) => (
        <span key={x.id} className="h-1.5 w-1.5 rounded-full" style={{ background: tagColor(x) }} />
      ))}
    </span>
  );
}

/** A popover listing every tag with a check mark; can create a new tag. */
export function TagMenu({
  trigger,
  selected,
  onToggle,
  allowCreate = true,
  align = "start",
}: {
  trigger: ReactNode;
  selected: number[];
  onToggle: (id: number, on: boolean) => void;
  allowCreate?: boolean;
  align?: "start" | "center" | "end";
}) {
  const { t } = useTranslation();
  const tags = useTags().data ?? [];
  const create = useCreateTag();
  const [name, setName] = useState("");
  const submit = () => {
    const n = name.trim();
    if (!n) return;
    create.mutate({ name: n, builtin: false }, { onSuccess: (id) => { setName(""); onToggle(id, true); } });
  };
  return (
    <Popover className="w-64" align={align} trigger={trigger}>
      <div className="max-h-72 overflow-y-auto py-1">
        {tags.map(({ tag, sessions }) => {
          const on = selected.includes(tag.id!);
          return (
            <button
              key={tag.id}
              onClick={() => onToggle(tag.id!, !on)}
              className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-xs hover:bg-surface-3"
            >
              <span className={cn("grid h-4 w-4 place-items-center rounded border", on ? "border-accent bg-accent text-accent-ink" : "border-line-strong")}>
                {on && <Check size={11} strokeWidth={3} />}
              </span>
              <span className="h-2 w-2 rounded-full" style={{ background: tagColor(tag) }} />
              <span className="min-w-0 flex-1 truncate text-fg">{tagLabel(t, tag)}</span>
              <span className="tabular text-fg-3">{sessions}</span>
            </button>
          );
        })}
      </div>
      {allowCreate && (
        <form
          className="flex gap-1 border-t border-line p-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            submit();
          }}
        >
          <Input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} placeholder={t("tags.newPlaceholder")} className="h-7 text-xs" />
          <Button type="submit" size="sm" variant="ghost" disabled={!name.trim() || create.isPending} aria-label={t("tags.create")}>
            <Plus size={13} />
          </Button>
        </form>
      )}
      {create.error && <p className="px-2.5 pb-2 text-[11px] text-bad">{t("tags.createError")}</p>}
    </Popover>
  );
}

/** Tags and the note of one session (drawer). */
export function SessionTagsEditor({ source, sessionId }: { source: string; sessionId: string }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const map = useTagMap();
  const st = useQuery({
    queryKey: ["session_tags", source, sessionId],
    queryFn: () => call<{ tags: number[]; note: string | null }>("session_tags", { source, sessionId }),
  });
  const tagSessions = useTagSessions();
  const keys = [{ source, sessionId }];
  const [note, setNote] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const loaded = st.data?.note ?? "";
  const value = note ?? loaded;
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const saveNote = useMutation({
    mutationFn: (text: string) => call("note_set", { source, sessionId, note: text }),
    onSuccess: () => {
      setSaved(true);
      void qc.invalidateQueries({ queryKey: ["session_tags", source, sessionId] });
      void qc.invalidateQueries({ queryKey: ["sessions"] });
    },
  });
  useEffect(() => () => clearTimeout(timer.current), []);
  const onNote = (text: string) => {
    setNote(text);
    setSaved(false);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => saveNote.mutate(text), 700);
  };
  const ids = st.data?.tags ?? [];
  const incognito = !!useSettings().data?.incognito;
  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center gap-1.5">
        {ids.map((id) => {
          const tag = map.get(id);
          return tag ? <TagChip key={id} tag={tag} onRemove={() => tagSessions.mutate({ keys, remove: [id] })} /> : null;
        })}
        <TagMenu
          selected={ids}
          onToggle={(id, on) => tagSessions.mutate({ keys, ...(on ? { add: [id] } : { remove: [id] }) })}
          trigger={
            <button className="inline-flex h-6 items-center gap-1 rounded-full border border-dashed border-line-strong px-2 text-[11px] text-fg-3 hover:text-fg">
              <TagIcon size={11} />
              {t("tags.add")}
            </button>
          }
        />
      </div>
      {incognito ? (
        <p className="rounded-lg border border-dashed border-line-strong px-2.5 py-2 text-[12px] text-fg-3" data-testid="note-hidden">
          {t("incognito.noteHidden")}
        </p>
      ) : (
      <div className="relative">
        <textarea
          value={value}
          maxLength={2000}
          onChange={(e) => onNote(e.target.value)}
          placeholder={t("tags.notePlaceholder")}
          aria-label={t("tags.note")}
          rows={2}
          className="w-full resize-y rounded-lg border border-line-strong bg-bg-elev px-2.5 py-2 text-[13px] text-fg outline-none transition-colors placeholder:text-fg-3 focus:border-accent/60"
        />
        {saved && <span className="absolute bottom-2 right-2.5 text-[10px] text-fg-3">{t("tags.noteSaved")}</span>}
      </div>
      )}
    </div>
  );
}

const RULE_KINDS: RuleKind[] = ["project", "branch_prefix", "tool"];

/** Settings: tags with colours, custom tags, auto-tag rules. */
export function TagManager() {
  const { t } = useTranslation();
  const tags = useTags().data ?? [];
  const done = useInvalidateTags();
  const save = useCreateTag();
  const del = useMutation({ mutationFn: (id: number) => call("tag_delete", { id }), onSuccess: done });
  const rules = useQuery({ queryKey: ["tag_rules"], queryFn: () => call<TagRule[]>("tag_rules") });
  const saveRule = useMutation({ mutationFn: (rule: TagRule) => call("tag_rule_save", { rule }), onSuccess: done });
  const delRule = useMutation({ mutationFn: (id: number) => call("tag_rule_delete", { id }), onSuccess: done });
  const [confirm, setConfirm] = useState<TagInfo | null>(null);
  const [name, setName] = useState("");
  const [kind, setKind] = useState<RuleKind>("project");
  const [pattern, setPattern] = useState("");
  const [ruleTag, setRuleTag] = useState<number | null>(null);
  const byId = new Map(tags.map((i) => [i.tag.id!, i.tag]));
  const firstTag = tags[0]?.tag.id ?? null;
  const incognito = !!useSettings().data?.incognito;
  return (
    <div className="space-y-5">
      <div className="space-y-1">
        {tags.map((info) => (
          <div key={info.tag.id} className="flex items-center gap-3 rounded-lg px-2 py-1.5 hover:bg-surface-2">
            <label className="relative h-5 w-5 shrink-0 cursor-pointer overflow-hidden rounded-full border border-line-strong" title={t("tags.color")} style={{ background: tagColor(info.tag) }}>
              <input
                type="color"
                aria-label={t("tags.color")}
                className="absolute inset-0 cursor-pointer opacity-0"
                value={/^#[0-9a-f]{6}$/i.test(info.tag.color ?? "") ? info.tag.color : "#888888"}
                onChange={(e) => save.mutate({ ...info.tag, color: e.target.value })}
              />
            </label>
            <span className="flex-1 truncate text-[13px] text-fg">{tagLabel(t, info.tag)}</span>
            <span className="tabular text-[11px] text-fg-3">{t("tags.sessions", { count: info.sessions })}</span>
            {info.tag.builtin ? (
              <span className="w-7" />
            ) : (
              <button onClick={() => setConfirm(info)} className="rounded-md p-1.5 text-fg-3 hover:bg-surface-3 hover:text-bad" aria-label={t("tags.delete")}>
                <Trash2 size={13} />
              </button>
            )}
          </div>
        ))}
        <form
          className="flex gap-2 px-2 pt-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            if (name.trim()) save.mutate({ name: name.trim(), builtin: false }, { onSuccess: () => setName("") });
          }}
        >
          <Input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} placeholder={t("tags.newPlaceholder")} />
          <Button type="submit" size="sm" disabled={!name.trim()}>
            <Plus size={13} />
            {t("tags.create")}
          </Button>
        </form>
        <p className="px-2 text-[11px] text-fg-3">{t("tags.builtinHint")}</p>
      </div>

      <div>
        <div className="text-[13px] font-medium">{t("tags.rules.title")}</div>
        <p className="mt-0.5 text-xs text-fg-3">{t("tags.rules.subtitle")}</p>
        <div className="mt-3 space-y-1">
          {(rules.data ?? []).length === 0 && <p className="px-2 py-2 text-xs text-fg-3">{t("tags.rules.empty")}</p>}
          {(rules.data ?? []).map((r) => {
            const tag = byId.get(r.tagId);
            return (
              <div key={r.id} className="flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs hover:bg-surface-2">
                <span className="text-fg-3">{t(`tags.rules.kind.${r.kind}`)}</span>
                <span className="font-medium text-fg">{r.kind === "tool" ? toolName(r.pattern) : r.pattern}</span>
                <span className="text-fg-3">{t("tags.rules.then")}</span>
                {tag && <TagChip tag={tag} size="sm" />}
                <span className="flex-1" />
                <button onClick={() => delRule.mutate(r.id!)} className="rounded-md p-1.5 text-fg-3 hover:bg-surface-3 hover:text-bad" aria-label={t("tags.rules.delete")}>
                  <Trash2 size={13} />
                </button>
              </div>
            );
          })}
        </div>
        <form
          className="mt-2 flex flex-wrap items-center gap-2 px-2"
          onSubmit={(e) => {
            e.preventDefault();
            const tagId = ruleTag ?? firstTag;
            if (tagId !== null && pattern.trim()) saveRule.mutate({ tagId, kind, pattern: pattern.trim() }, { onSuccess: () => setPattern("") });
          }}
        >
          <Select value={kind} onChange={(e) => setKind(e.target.value as RuleKind)} className="w-auto" aria-label={t("tags.rules.kindLabel")}>
            {RULE_KINDS.map((k) => (
              <option key={k} value={k}>
                {t(`tags.rules.kind.${k}`)}
              </option>
            ))}
          </Select>
          {kind === "tool" ? (
            <Select value={pattern} onChange={(e) => setPattern(e.target.value)} className="w-40" aria-label={t("tags.rules.pattern")}>
              <option value="" />
              {TOOL_IDS.map((id) => (
                <option key={id} value={id}>
                  {toolName(id)}
                </option>
              ))}
            </Select>
          ) : (
            <Input value={pattern} onChange={(e) => setPattern(e.target.value)} placeholder={kind === "project" ? "project-a" : "fix/"} className="w-40" aria-label={t("tags.rules.pattern")} />
          )}
          <span className="text-xs text-fg-3">{t("tags.rules.then")}</span>
          <Select value={String(ruleTag ?? firstTag ?? "")} onChange={(e) => setRuleTag(Number(e.target.value))} className="w-36" aria-label={t("tags.title")}>
            {tags.map(({ tag }) => (
              <option key={tag.id} value={tag.id}>
                {tagLabel(t, tag)}
              </option>
            ))}
          </Select>
          <Button type="submit" size="sm" disabled={!pattern.trim() || incognito} title={incognito ? t("incognito.editBlocked") : undefined}>
            <Plus size={13} />
            {t("tags.rules.add")}
          </Button>
        </form>
      </div>

      <Dialog
        open={!!confirm}
        onOpenChange={(o) => !o && setConfirm(null)}
        title={t("tags.delete")}
        description={confirm ? t("tags.deleteConfirm", { name: confirm.tag.name, count: confirm.sessions }) : ""}
        footer={
          <>
            <Button variant="ghost" onClick={() => setConfirm(null)}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="danger"
              onClick={() => {
                if (confirm) del.mutate(confirm.tag.id!);
                setConfirm(null);
              }}
            >
              {t("tags.delete")}
            </Button>
          </>
        }
      />
    </div>
  );
}
