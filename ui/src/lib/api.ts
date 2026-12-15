// One transport for every screen: Tauri `invoke("api")` inside the app, or the localhost dev
// bridge (`/api/<cmd>`, proxied by Vite) in a plain browser.

type Unlisten = () => void;

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export class ApiError extends Error {}

export async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    try {
      return await invoke<T>("api", { cmd, args });
    } catch (e) {
      throw new ApiError(String(e));
    }
  }
  const res = await fetch(`/api/${cmd}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(args),
  });
  if (!res.ok) throw new ApiError(`HTTP ${res.status}`);
  const body = (await res.json()) as { ok: boolean; data?: T; error?: string };
  if (!body.ok) throw new ApiError(body.error ?? "error");
  return body.data as T;
}

/** Subscribe to a backend event (no-op in the browser). */
export function onEvent<T>(name: string, cb: (payload: T) => void): Unlisten {
  if (!isTauri) return () => {};
  let off: Unlisten | null = null;
  let cancelled = false;
  void import("@tauri-apps/api/event").then(({ listen }) =>
    listen<T>(name, (e) => cb(e.payload)).then((u) => {
      if (cancelled) u();
      else off = u;
    }),
  );
  return () => {
    cancelled = true;
    off?.();
  };
}

/** Save a file: native dialog in the app, a download in the browser. */
export async function saveFile(name: string, data: Blob): Promise<boolean> {
  if (isTauri) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({ defaultPath: name });
    if (!path) return false;
    const { invoke } = await import("@tauri-apps/api/core");
    const bytes = Array.from(new Uint8Array(await data.arrayBuffer()));
    await invoke("save_bytes", { path, bytes });
    return true;
  }
  const url = URL.createObjectURL(data);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  return true;
}

/** Pick a file to read (absolute path); `null` when cancelled or unavailable. */
export async function pickFile(extensions: string[]): Promise<string | null> {
  if (!isTauri) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const p = await open({ multiple: false, filters: [{ name: extensions.join(", "), extensions }] });
  return typeof p === "string" ? p : null;
}

export async function pickFolder(): Promise<string | null> {
  if (!isTauri) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const p = await open({ directory: true, multiple: false });
  return typeof p === "string" ? p : null;
}

/** Ask where to save a file (app only); `null` when cancelled or in the browser. */
export async function pickSavePath(name: string): Promise<string | null> {
  if (!isTauri) return null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return (await save({ defaultPath: name })) ?? null;
}
