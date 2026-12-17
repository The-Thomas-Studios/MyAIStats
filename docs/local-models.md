# Local models: Ollama and LM Studio

Ollama and LM Studio keep no logs with token counts, so their use cannot be read from files the
way other tools are. MyAIStats can count it with an opt-in **recording proxy**: a small HTTP
server on `127.0.0.1` that your coding tool talks to instead of the model server. The proxy
passes every request on unchanged and streams the answer back unchanged, reading only the
numbers out of it as it goes by.

Both proxies are off by default. They are turned on in **Settings → Network** or in the first-run
dialog, each behind a consent text that says what is read and kept.

## Setting it up

| | Ollama | LM Studio |
| --- | --- | --- |
| Setting | Count Ollama requests | Count LM Studio requests |
| Proxy listens on | `http://127.0.0.1:11435` | `http://127.0.0.1:1235` |
| Forwards to | `http://127.0.0.1:11434` | `http://127.0.0.1:1234` |
| Point your tool at | `http://127.0.0.1:11435` (Ollama's CLI: `OLLAMA_HOST=127.0.0.1:11435`) | `http://127.0.0.1:1235/v1` as the OpenAI-compatible base URL |

Both ports and both model server addresses can be changed under the switch. The proxy only ever
listens on `127.0.0.1`; other computers cannot reach it. If the port is taken, Settings says so
and the proxy stays off until another port is set. The proxies run only while the desktop app
runs; tools pointed at them get "502 Bad Gateway" with a short note when the model server is
not reachable.

Only tools pointed at the proxy are counted. Requests that go to the model server directly are
invisible to MyAIStats.

## What is read

The request body is passed on as it is; only its `model` field is read, as a fallback when the
answer names no model. Headers are passed on except hop-by-hop ones (`Connection`,
`Transfer-Encoding`, …) and `Accept-Encoding`, so the answer comes back uncompressed and
readable.

From the answer (`core::local::Meter`), line by line for streams (NDJSON or server-sent
events) and whole for plain JSON up to 32 MB:

| API | Fields |
| --- | --- |
| Ollama native (`/api/chat`, `/api/generate`, `/api/embed`) | `model`, `prompt_eval_count`, `eval_count` (final `done: true` object) |
| OpenAI-compatible (`/v1/chat/completions`, `/v1/completions`, `/v1/embeddings`) | `model`, `usage.prompt_tokens`, `usage.completion_tokens`, `prompt_tokens_details.cached_tokens`, `completion_tokens_details.reasoning_tokens` |
| Responses API (`/v1/responses`) | `response.model`, `response.usage.input_tokens` / `output_tokens` / `output_tokens_details.reasoning_tokens` |
| Anthropic-style (`/v1/messages`) | `message.model`, `usage.input_tokens`, `usage.output_tokens`, `usage.cache_read_input_tokens` |
| LM Studio REST (`/api/v0/…`, `/api/v1/…`) | `model`, `usage` as above, `stats.input_tokens`, `stats.total_output_tokens`, `stats.reasoning_output_tokens` |

Cached tokens are split out of the prompt and reasoning tokens out of the output, so the buckets
stay disjoint. Text fields (`content`, `delta`, `message`, `response`, …) are never looked at.

A streamed answer without any counts (an OpenAI-compatible stream without
`stream_options.include_usage`) is **estimated**: its output is the number of streamed parts
that carry a delta, its input is unknown. Such requests are marked "estimated" on the Tools page
(their event key ends in `:e`). Answers with no numbers at all (model lists, downloads, errors)
are not recorded.

The proxy also measures the time from sending the request to the first and to the last byte of
the answer. These feed **answering time**, **time to the first token** and **speed** (output
tokens per second between the first and last byte), and the model speed by day chart of
[time-and-pace.md](time-and-pace.md).

## How it is stored

Each answer becomes one usage event under source `ollama` or `lmstudio` on this machine, with
its time in `request_timing`. Requests of one tool with less than 30 minutes between them form
one session (`<source>-<time of the first request>`). The tool's own cost is 0; the API cost is
the cloud equivalent below, so the "reported" cost mode counts local models as free and the
"API" mode shows what they would have cost.

Measured requests are kept in memory and stored on the next background tick (every 15 seconds).
Prompts and answers are never written anywhere.

## Cloud equivalent

A local model is priced as a similar cloud model (`core::local::equivalent`):

1. **The same open model sold by a cloud host.** The model id is split into name tokens and a
   size: the Ollama tag adds only the size (`qwen2.5-coder:7b-instruct-q4_K_M` →
   `qwen 2.5 coder 7b`), a publisher before `/` and words like `instruct`, `gguf`, `mlx` or
   quantisation suffixes are dropped (`lmstudio-community/Meta-Llama-3.1-8B-Instruct-GGUF` →
   `llama 3.1 8b`). Every priced entry of the price list whose key contains all these tokens is
   a candidate (`groq/llama-3.1-8b-instant`, `together_ai/…/meta-llama-3.1-8b-instruct-turbo`, …);
   free local listings are ignored. The median price wins.
2. **Otherwise a model of similar size:** up to 10B parameters → `gpt-4.1-nano`, up to 40B →
   `gpt-4.1-mini`, larger → `gpt-4.1`, size unknown → `gpt-4.1-mini`. Embedding models →
   `text-embedding-3-small`.

A price set for the local model id itself in Settings → Prices wins over both. The Tools page
shows the equivalent next to each model.

## Where it shows

- **Tools → Local models:** requests, tokens, answering time and cloud cost in the period, and per
  model: tokens, speed, median time to the first token, the cloud equivalent and its cost.
- Every other screen: Ollama and LM Studio are tools like any other (tool filter, overview,
  tokens, sessions, time).

## Limits of the data

- Only requests through the proxy are counted; nothing before it was turned on.
- No project folder: the proxy cannot tell which project a request came from.
- Estimated requests have no input tokens, so their cost is too low.
- No limits: local models have none.
