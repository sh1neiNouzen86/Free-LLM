/**
 * Free-LLM Pi extension
 *
 * Bridges the Pi agent to the Free-LLM native desktop app over its local IPC
 * socket, so the agent can discover free LLM providers/models and run inference
 * through them without the app being the primary interface.
 *
 * The extension is transport-thin: it talks the same versioned JSON protocol as
 * the CLI (`crates/ipc`), and never touches credentials or endpoints itself —
 * key storage, endpoint validation, and free-tier honesty all stay in the app.
 *
 * Install: copy this directory to ~/.pi/agent/extensions/free-llm/ (or load with
 * `pi -e ./extensions/pi/index.ts`). Start the backend first:
 *   free-llm            (desktop app)   or   free-llm-cli serve   (headless)
 */

import { Type } from "typebox";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { FreeLLMClient, socketPath, type WireMessage } from "./socket.ts";

/** Lazily-created, reused client. Recreated after a disconnect. */
let client: FreeLLMClient | null = null;
let connecting: Promise<FreeLLMClient> | null = null;

async function getClient(): Promise<FreeLLMClient> {
  if (client) return client;
  if (!connecting) {
    connecting = (async () => {
      const c = new FreeLLMClient(socketPath());
      await c.connect();
      client = c;
      connecting = null;
      return c;
    })();
  }
  try {
    return await connecting;
  } finally {
    connecting = null;
  }
}

function isConnectionError(err: unknown): boolean {
  const msg = String((err as Error)?.message ?? "");
  return /cannot reach|connection closed|not connected|ECONNREFUSED|ENOENT/.test(msg);
}

function downHint(err: unknown): string {
  return (
    `Free-LLM backend is not reachable (${(err as Error).message}). ` +
    `Start it first: run the Free-LLM desktop app, or 'free-llm-cli serve' for headless use.`
  );
}

function entryLine(e: Record<string, unknown>): string {
  const model = e.model as Record<string, unknown> | undefined;
  const id = model?.id ?? "?";
  const provider = e.provider_slug ?? "?";
  const free = e.free_tier_usable ? "free" : String(e.free_tier ?? "unknown");
  const verified = e.verified ? "verified" : "unverified";
  return `${provider} / ${id}  [${free}, ${verified}]`;
}

export default function freeLlmExtension(pi: ExtensionAPI) {
  // ---- Tool: search the free-model catalog ----
  pi.registerTool({
    name: "free_llm_search",
    label: "Free-LLM Search",
    description:
      "Search the Free-LLM catalog of free LLM providers and models. " +
      "Returns provider slug, model id, free-tier status, and whether the provider is verified.",
    promptSnippet: "Search Free-LLM for free LLM providers and models",
    parameters: Type.Object({
      query: Type.String({ description: "Search terms, e.g. 'code', 'llama', 'vision'" }),
      free_only: Type.Optional(Type.Boolean({ description: "Only usable-free providers (default true)" })),
    }),
    async execute(_toolCallId, params, signal, _onUpdate, _ctx) {
      try {
        const c = await getClient();
        const results = await c.search(params.query, params.free_only !== false);
        if (results.length === 0) {
          return { content: [{ type: "text", text: "No matching free models found." }], details: { count: 0 } };
        }
        const lines = results.slice(0, 40).map(entryLine);
        return {
          content: [{ type: "text", text: lines.join("\n") }],
          details: { count: results.length, results: results.slice(0, 40) },
        };
      } catch (err) {
        if (isConnectionError(err)) return { content: [{ type: "text", text: downHint(err) }], details: {} };
        throw err;
      }
    },
  });

  // ---- Tool: list providers ----
  pi.registerTool({
    name: "free_llm_providers",
    label: "Free-LLM Providers",
    description:
      "List Free-LLM catalog providers with their free-tier status, verification, and model counts.",
    promptSnippet: "List Free-LLM providers",
    parameters: Type.Object({
      free_only: Type.Optional(Type.Boolean({ description: "Only usable-free providers (default true)" })),
    }),
    async execute(_toolCallId, params, _signal, _onUpdate, _ctx) {
      try {
        const c = await getClient();
        let providers = await c.providers();
        if (params.free_only !== false) {
          providers = providers.filter((p) => p.free_tier_usable === true);
        }
        const lines = providers.slice(0, 60).map((p) => {
          const verified = p.verified ? "verified" : "unverified";
          const needsKey = p.needs_key ? "key required" : "no key";
          return `${p.slug}  [${p.free_tier}, ${verified}, ${needsKey}, ${p.model_count} models]`;
        });
        return {
          content: [{ type: "text", text: lines.join("\n") || "No providers found." }],
          details: { count: providers.length },
        };
      } catch (err) {
        if (isConnectionError(err)) return { content: [{ type: "text", text: downHint(err) }], details: {} };
        throw err;
      }
    },
  });

  // ---- Tool: chat with a free model ----
  pi.registerTool({
    name: "free_llm_chat",
    label: "Free-LLM Chat",
    description:
      "Send a prompt to a free LLM model through the Free-LLM backend and return the response. " +
      "Use free_llm_search first to pick a provider and model. Requires the provider to be usable-free " +
      "or to have a key stored in the Free-LLM app.",
    promptSnippet: "Run inference on a free LLM via Free-LLM",
    parameters: Type.Object({
      provider: Type.String({ description: "Provider slug, e.g. 'aethercomputee'" }),
      model: Type.String({ description: "Model id, e.g. 'Llama-3.2-1B-Instruct'" }),
      prompt: Type.String({ description: "The user prompt / instruction to send" }),
      system: Type.Optional(Type.String({ description: "Optional system prompt" })),
    }),
    async execute(toolCallId, params, signal, onUpdate, _ctx) {
      try {
        const c = await getClient();
        const messages: WireMessage[] = [];
        if (params.system) messages.push({ role: "system", content: params.system });
        messages.push({ role: "user", content: params.prompt });

        let text = "";
        const { text: finalText, done } = await c.chat(
          params.provider,
          params.model,
          messages,
          (chunk) => {
            text += chunk;
            onUpdate?.({ content: [{ type: "text", text }], details: { streaming: true } });
          },
          signal,
        );

        const notes: string[] = [];
        if (done?.used_fallback) notes.push(`fallback: ${done.fallback_reason ?? "yes"}`);
        if (done?.input_tokens != null && done?.output_tokens != null) {
          notes.push(`${done.input_tokens} in / ${done.output_tokens} out tokens`);
        }
        const suffix = notes.length ? `\n\n[${notes.join(", ")}]` : "";

        return {
          content: [{ type: "text", text: finalText + suffix }],
          details: { provider: params.provider, model: params.model, done: done ?? null },
        };
      } catch (err) {
        if (isConnectionError(err)) return { content: [{ type: "text", text: downHint(err) }], details: {} };
        throw err;
      }
    },
  });

  // ---- Command: /free-llm status ----
  pi.registerCommand("free-llm", {
    description: "Show Free-LLM backend status and catalog size",
    handler: async (_args, ctx) => {
      try {
        const c = await getClient();
        const hello = await c.hello();
        const providers = await c.providers();
        const usable = providers.filter((p) => p.free_tier_usable === true).length;
        ctx.ui.notify(
          `Free-LLM online (protocol v${hello.protocol}). ` +
            `${providers.length} providers, ${usable} usable-free. ` +
            `OS credential store: ${hello.os_store ? "yes" : "no"}.`,
          "info",
        );
      } catch (err) {
        ctx.ui.notify(downHint(err), "warning");
      }
    },
  });
}