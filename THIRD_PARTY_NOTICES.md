# Third-party notices

MyAIStats ports small parts of the following MIT-licensed projects. Every ported piece carries a
`// Ported from <project> <path> (MIT)` comment at the place it is used.

## Tokscale

https://github.com/junhoyeo/tokscale

Used for: parser rules and field layouts of Gemini CLI, Google Antigravity (protobuf field map,
`SessionModels` model recovery, model alias table), Cursor (CSV layouts, dashboard request
shape, Cursor price table), GitHub Copilot, Cline / Roo Code / Kilo Code, Cline CLI, OpenCode /
Kilo CLI, Qwen, Droid, Goose, Kimi, Grok, Zed and Amp; the Claude Code merge rules; the model
matching order and general model aliases; the Anthropic OAuth usage request shape.

Files: `crates/core/src/sources/*.rs`, `crates/core/src/merge.rs`,
`crates/core/src/pricing/{mod,matching}.rs`, `crates/core/src/net.rs`.

Also used for: the JSON shapes of `tokscale --json`, `models`, `monthly`, `sessions` and `graph`
and of the custom pricing file, read and written by `crates/core/src/interop/`. The test fixture
`crates/core/tests/fixtures/interop/tokscale-graph.json` is a shortened copy of the project's
`packages/frontend/public/sample-data.json`.

```
MIT License

Copyright (c) 2025 Junho Yeo

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## ccusage

https://github.com/ryoppippi/ccusage

Used for: Claude Code config-dir resolution and transcript loading, provider cache-rate
defaults, whole-request long-context vendors and fast-mode multipliers.

Files: `crates/core/src/sources/claude_code.rs`, `crates/core/src/pricing/mod.rs`.

Also used for: the JSON shapes of `daily`, `monthly` and `session` reports, read and written by
`crates/core/src/interop/`. The test fixtures `crates/core/tests/fixtures/interop/ccusage-*.json`
are copies of the project's golden test output (`rust/crates/ccusage/tests/snapshots`), with
project directories renamed to `/home/demo/project-*` and two files shortened.

```
MIT License

Copyright (c) 2025 ryoppippi

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Claude Code Usage Monitor

https://github.com/CodeZeno/Claude-Code-Usage-Monitor

Used for: where the Claude desktop app on Windows keeps its OAuth token cache, the cache keys
and the format of its entries.

Files: `crates/core/src/claude_desktop.rs`.

```
MIT License

Copyright (C) 2026 Code Zeno Pty Ltd

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## LiteLLM price data

`crates/core/data/litellm-prices.json` is a filtered copy of LiteLLM's
`model_prices_and_context_window.json` (https://github.com/BerriAI/litellm, MIT License,
Copyright (c) 2023 Berri AI).
