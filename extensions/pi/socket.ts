//! Minimal Unix-socket client for the Free-LLM native IPC protocol.
//!
//! Mirrors `crates/ipc/src/{protocol,client}.rs`: newline-delimited JSON over a
//! per-user socket. Requests carry an `id`; the matching response arrives on the
//! same connection, and `chat.start` additionally pushes `event` lines tagged
//! with a `stream` id until `done`/`error`.
//!
//! This module is transport only. It has no opinion about models, providers, or
//! credentials; the extension layer decides what to expose to the agent.

import * as net from "node:net";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

export const PROTOCOL_VERSION = 1;

export interface WireMessage {
  role: "system" | "user" | "assistant";
  content: string;
}

export interface IpcError {
  code: string;
  message: string;
}

export interface Response {
  v: number;
  id: string;
  ok: boolean;
  result?: unknown;
  error?: IpcError;
}

export interface Event {
  v: number;
  stream: string;
  kind: "delta" | "done" | "error";
  payload: unknown;
}

export interface ChatDone {
  used_fallback: boolean;
  fallback_reason: string | null;
  input_tokens: number | null;
  output_tokens: number | null;
  elapsed_ms: number | null;
}

export interface HelloResult {
  capabilities: string[];
  os_store: boolean;
  protocol: number;
}

/** Resolve the socket path using the same rules as the Rust server. */
export function socketPath(): string {
  const runtime = process.env.XDG_RUNTIME_DIR;
  if (runtime) {
    try {
      if (fs.statSync(runtime).isDirectory()) {
        return path.join(runtime, "free-llm-ipc.sock");
      }
    } catch {
      /* fall through to state dir */
    }
  }
  const xdgState = process.env.XDG_STATE_HOME || path.join(os.homedir(), ".local", "state");
  return path.join(xdgState, "free-llm", "free-llm-ipc.sock");
}

/** A single in-flight request awaiting its response. */
interface Pending {
  resolve: (value: Response) => void;
  reject: (reason: Error) => void;
}

export class FreeLLMClient {
  private socket: net.Socket | null = null;
  private buffer = "";
  private nextId = 1;
  private pending = new Map<string, Pending>();
  private eventHandlers = new Map<string, (event: Event) => void>();
  private closed = false;

  private readonly path: string;

  constructor(path: string = socketPath()) {
    this.path = path;
  }

  /** Connect and complete the `hello` handshake. Throws if the server is down. */
  async connect(): Promise<HelloResult> {
    if (this.socket) return this.hello();
    const socket = net.connect({ path: this.path });
    this.socket = socket;
    socket.setNoDelay(true);

    socket.on("data", (chunk) => this.onData(chunk));
    socket.on("close", () => this.onClose());
    socket.on("error", (err) => this.onError(err));

    await new Promise<void>((resolve, reject) => {
      const onReady = () => {
        socket.off("error", onError);
        resolve();
      };
      const onError = (err: Error) => {
        socket.off("ready", onReady);
        reject(new Error(`cannot reach Free-LLM at ${this.path}: ${err.message}`));
      };
      socket.once("ready", onReady);
      socket.once("error", onError);
      // If the socket closes before we are ready, surface it.
      socket.once("close", () => {
        socket.off("ready", onReady);
        socket.off("error", onError);
        reject(new Error(`cannot reach Free-LLM at ${this.path}: connection closed`));
      });
    });

    return this.hello();
  }

  private hello(): Promise<HelloResult> {
    return this.request<HelloResult>("hello", { client: "pi-extension" });
  }

  async providers(): Promise<Array<Record<string, unknown>>> {
    const r = await this.request<{ providers?: unknown[] }>("catalog.providers", {});
    return (r.providers as Array<Record<string, unknown>>) ?? [];
  }

  async models(provider: string): Promise<Array<Record<string, unknown>>> {
    const r = await this.request<{ models?: unknown[] }>("catalog.models", { provider });
    return (r.models as Array<Record<string, unknown>>) ?? [];
  }

  async search(query: string, freeOnly = true): Promise<Array<Record<string, unknown>>> {
    const r = await this.request<{ results?: unknown[] }>("catalog.search", {
      query,
      free_only: freeOnly,
    });
    return (r.results as Array<Record<string, unknown>>) ?? [];
  }

  async settings(): Promise<Record<string, unknown>> {
    return (await this.request<Record<string, unknown>>("settings.get", {})) ?? {};
  }

  async setKey(provider: string, key: string): Promise<void> {
    await this.request("keys.set", { provider, key });
  }

  async hasKey(provider: string): Promise<boolean> {
    const r = await this.request<{ has_key?: boolean }>("keys.has", { provider });
    return Boolean(r.has_key);
  }

  /**
   * Run a chat to completion. `onDelta` receives each text chunk as it streams.
   * Resolves with the final text plus the `done` outcome. Rejects on a provider
   * or protocol error.
   */
  async chat(
    provider: string,
    model: string,
    messages: WireMessage[],
    onDelta?: (text: string) => void,
    signal?: AbortSignal,
  ): Promise<{ text: string; done: ChatDone | null }> {
    const stream = `s${this.nextId++}`;
    let text = "";
    let done: ChatDone | null = null;
    let settle: (() => void) | undefined;
    let failure: Error | undefined;

    const finished = new Promise<void>((resolve) => {
      settle = resolve;
    });

    this.eventHandlers.set(stream, (event) => {
      if (event.kind === "delta") {
        const payload = event.payload as { text?: string } | string;
        const chunk =
          typeof payload === "string"
            ? payload
            : (payload.text ?? "");
        if (chunk) {
          text += chunk;
          onDelta?.(chunk);
        }
      } else if (event.kind === "done") {
        done = event.payload as ChatDone;
        settle?.();
      } else if (event.kind === "error") {
        const err = event.payload as IpcError;
        failure = new Error(err.message || "chat failed");
        settle?.();
      }
    });

    const onAbort = () => {
      this.socket?.destroy();
      failure = failure ?? new Error("chat aborted");
      settle?.();
    };
    signal?.addEventListener("abort", onAbort, { once: true });

    try {
      // Ack first; the server then pushes events for `stream`.
      await this.request("chat.start", {
        provider,
        model,
        messages,
        stream,
      });
      await finished;
    } finally {
      this.eventHandlers.delete(stream);
      signal?.removeEventListener("abort", onAbort);
    }

    if (failure) throw failure;
    return { text, done };
  }

  /** Send one request and await its matching response. */
  private request<T>(method: string, params: Record<string, unknown>): Promise<T> {
    if (!this.socket || this.closed) {
      return Promise.reject(new Error("not connected to Free-LLM"));
    }
    const id = `c${this.nextId++}`;
    const payload = JSON.stringify({
      type: "request",
      v: PROTOCOL_VERSION,
      id,
      method,
      params,
    });
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, {
        resolve: (resp) => {
          if (resp.ok) resolve(resp.result as T);
          else reject(new Error(resp.error?.message || `request ${method} failed`));
        },
        reject,
      });
      this.socket!.write(payload + "\n");
    });
  }

  private onData(chunk: Buffer): void {
    this.buffer += chunk.toString("utf8");
    let newline: number;
    while ((newline = this.buffer.indexOf("\n")) >= 0) {
      const line = this.buffer.slice(0, newline).trim();
      this.buffer = this.buffer.slice(newline + 1);
      if (!line) continue;
      let msg: unknown;
      try {
        msg = JSON.parse(line);
      } catch {
        continue; // ignore malformed lines
      }
      this.route(msg);
    }
  }

  private route(msg: any): void {
    if (msg && msg.type === "response" && typeof msg.id === "string") {
      const pending = this.pending.get(msg.id);
      if (pending) {
        this.pending.delete(msg.id);
        pending.resolve(msg as Response);
      }
      return;
    }
    if (msg && msg.type === "event" && typeof msg.stream === "string") {
      const handler = this.eventHandlers.get(msg.stream);
      handler?.(msg as Event);
    }
  }

  private onClose(): void {
    this.closed = true;
    for (const [, pending] of this.pending) {
      pending.reject(new Error("Free-LLM connection closed"));
    }
    this.pending.clear();
  }

  private onError(err: Error): void {
    // Surface on any still-pending request; the close handler covers the rest.
    for (const [, pending] of this.pending) {
      pending.reject(err);
    }
    this.pending.clear();
  }

  close(): void {
    this.closed = true;
    this.socket?.destroy();
    this.socket = null;
  }
}