# MyAIStats

Ein lokales Desktop-Dashboard für Ihre Nutzung von KI-Programmierwerkzeugen. MyAIStats liest die
Protokolle, die Claude Code, Codex CLI, Gemini CLI, Google Antigravity, GitHub Copilot, Cline,
Roo Code, Kilo Code, OpenCode und andere Werkzeuge ohnehin auf Ihrem Computer hinterlassen. Es
zeigt, wie viele Tokens Sie verbraucht haben, was das zu API-Preisen kosten würde, welche
Werkzeuge und Modelle Sie bevorzugen, wann Sie arbeiten und wie nah Sie an den Limits Ihres
Abonnements sind.

Vollständig lokal: kein Konto, keine Telemetrie, nichts wird hochgeladen. Läuft unter
Windows 10/11, macOS und Linux.

[English](README.md) · [Русский](README.ru.md) · Deutsch · [Español](README.es.md)

![Übersicht, dunkles Design](docs/screenshots/overview-dark.png)

## Funktionen

- **Übersicht:** heute, Woche, Monat und gesamt in Tokens und Dollar. Amortisation des
  Abonnements („Claude Max kostet $100, Sie haben zu API-Preisen $640 verbraucht“), Serien, die
  teuerste Sitzung, eine Prognose für den Monat und Hinweise auf ungewöhnliche Ausgaben.
- **Tokens & Kosten:** Eingabe, Ausgabe, Reasoning, Cache-Lesen und Cache-Schreiben über die
  Zeit, Kosten nach Werkzeug oder Modell. Die gemeldeten Kosten stehen neben den
  API-Äquivalentkosten, dazu ein Bereich „Was wäre mit Modell X“.
- **Werkzeuge & Modelle:** Favoriten nach Tokens, Kosten oder Sitzungen und wie sich Ihre
  Vorlieben von Monat zu Monat verschoben haben.
- **Zeit:** eine Jahres-Heatmap, aktive Stunden pro Tag, Stunde × Wochentag, Serien und ein
  Nachteulen- oder Frühaufsteher-Abzeichen.
- **Projekte und Sitzungen:** Ausgaben pro Repository (Worktrees werden ihrem Repository
  zugeordnet). Die Sitzungen stehen in einer virtualisierten, durchsuchbaren Tabelle mit
  Zeitleiste pro Anfrage, Tags und Notizen. Die optionale **Git-Verknüpfung** ordnet Sitzungen
  Commits, Branches und PRs zu.
- **Einsparungen:** wo ein günstigeres Modell, besseres Caching oder ein kleinerer Kontext Geld
  gespart hätte.
- **Effizienz:** Sitzungszustand (A–F mit Gründen), Geld, das bei fehlgeschlagenen, abgelehnten
  und unterbrochenen Aufrufen verloren ging, das Gewicht von CLAUDE.md, MCP-Servern und Skills in
  jeder Anfrage, Komprimierungen, Berechtigungsanfragen mit kopierbaren Regelvorschlägen,
  ungenutzte MCP-Server und Skills und der Subagenten-Baum jeder Sitzung.
- **Zeit und Tempo:** wie lange die KI arbeitet, während du wartest, und wie lange sie auf dich
  wartet, Modelltempo pro Tag mit markierten langsamen Tagen und die besten Stunden für schwere
  Arbeit.
- **Code:** die Art der Arbeit jeder Sitzung (Feature, Bugfix, Refactoring, Tests, Doku) aus
  Branch, Commit-Nachrichten und geänderten Dateien, von Hand korrigierbar; wie viel KI-Code nach
  7, 30 und 90 Tagen noch da ist; Kosten nach Ordner und Datei als Treemap; Sprachen und der
  erkannte Stack jedes Projekts.
- **Konten:** ein privates und ein Arbeitskonto in Claude Code, Codex oder Gemini CLI werden an
  ihren Konfigurationsordnern erkannt; Filter nach Konto auf jedem Bildschirm, eigene Namen und
  Limits pro Konto.
- **Lokale Modelle:** Ollama- und LM-Studio-Anfragen, gezählt von einem Proxy auf 127.0.0.1
  (Opt-in): Tokens, Tempo, Zeit bis zum ersten Token und was dieselben Tokens bei einem ähnlichen
  Cloud-Modell kosten würden.
- **Ansicht auf dem Handy:** eine Seite nur zum Ansehen auf dem Handy im selben Netzwerk,
  verbunden per einmaligem QR-Code; Inkognito gilt, ein Knopf trennt alle Geräte.
- **Limits:**
  - 5-Stunden- und Wochenfenster von Claude Code: aus den offiziellen Statuszeilen-Daten
    (Statuszeilen-Helfer) oder aus einer Anfrage an Anthropic
    (standardmäßig an); nie geschätzt;
  - Codex-Limits aus den eigenen Protokollen und Antigravity-Kontingente;
  - Budgets mit Hinweisen im Infobereich und Benachrichtigungen.
- **Wrapped:** Monats- und Jahresrückblick als Karten, Export als PNG, ZIP oder Video.
- **Erfolge:** über 20 Abzeichen, rückwirkend berechnet.
- **3D-Stadt** Ihres Jahres bei Nacht: ein Viertel pro Monat, ein Gebäude pro Tag, Qualität passend
  zum Gerät; als STL für den 3D-Druck exportierbar.
- **Wochenbericht** als Markdown oder HTML und eine SVG-**Statistikkarte** für Ihr GitHub-README.
- **MCP-Server:** Fragen Sie Ihr KI-Werkzeug nach Ihrer eigenen Nutzung (nur lesend). Siehe
  [docs/mcp.md](docs/mcp.md).
- **Quell-Plugins:** Fügen Sie ein neues Werkzeug als WebAssembly-Plugin in einer Sandbox hinzu.
  Siehe [docs/plugins.md](docs/plugins.md).
- **Befehlspalette** (`Strg/Cmd+K`) für Ansichten, Einstellungen, Sitzungen und Aktionen.
- **Inkognito-Modus** (`Strg+Umschalt+H` oder Infobereich): Projekt-, Repository- und
  Rechnernamen werden überall, auch in Exporten und Benachrichtigungen, zu „Project A“ und
  „Machine 1“. Gedacht für die Bildschirmfreigabe.
- **Designs:** dunkel, hell, Neon, Terminal und Pastell, dazu eine eigene Akzentfarbe (der
  Kontrast wird automatisch angepasst).
- **Portable Version** für einen USB-Stick. Siehe [docs/portable.md](docs/portable.md).
- Import aus und Export nach **ccusage** und **Tokscale**. Export als CSV und JSON, Sicherung und
  Wiederherstellung.
- Englisch, Russisch, Deutsch und Spanisch.

| | | |
| --- | --- | --- |
| ![Tokens](docs/screenshots/tokens.png) | ![Zeit](docs/screenshots/time.png) | ![Sitzungen](docs/screenshots/sessions.png) |
| ![Limits](docs/screenshots/limits.png) | ![Stadt](docs/screenshots/city.png) | ![Befehlspalette](docs/screenshots/palette.png) |

### Designs

| Dunkel | Hell | Neon | Terminal | Pastell |
| --- | --- | --- | --- | --- |
| ![Dunkel](docs/screenshots/theme-dark.png) | ![Hell](docs/screenshots/theme-light.png) | ![Neon](docs/screenshots/theme-neon.png) | ![Terminal](docs/screenshots/theme-terminal.png) | ![Pastell](docs/screenshots/theme-pastel.png) |

Alle Bildschirmfotos stammen aus dem Demo-Modus mit synthetischen Daten.

## Datenschutz

- **Nur lokal.** Standardmäßig stellt die App drei Arten von Netzwerkanfragen; jede lässt sich
  in den Einstellungen abschalten:
  - einmal am Tag die öffentliche LiteLLM-Preisliste (abgeschaltet wird eine mitgelieferte Kopie
    verwendet);
  - „Meine Claude-Limits bei Anthropic abfragen“: die Limits Ihres Claude-Plans vom inoffiziellen
    Nutzungs-Endpunkt von Anthropic, höchstens einmal pro Minute, mit der Anmeldung von Claude
    Code oder der Claude-App. Ohne Anmeldung wird nichts gesendet; abgeschaltet kommen die Claude-Limits vom
    Statuszeilen-Helfer;
  - „Meine Claude-Code-Cloud-Sitzungen zählen“: Token- und Kostensummen der Claude-Code-Sitzungen
    in Anthropics Cloud (claude.ai/code, GitHub, Claude-App), alle 10 Minuten aus der
    inoffiziellen Sessions-API mit derselben Anmeldung und demselben Host. Titel und
    Unterhaltungen werden nie gelesen.

  Alle anderen Netzwerkfunktionen bleiben aus, bis Sie sie einschalten und einem
  Zustimmungsdialog zustimmen:
  - der lokale Antigravity-Sprachserver auf `127.0.0.1`;
  - der Zähl-Proxy für Ollama und LM Studio auf `127.0.0.1` (nur Zahlen, nie Prompts);
  - die Ansicht auf dem Handy im lokalen Netzwerk (einmaliger QR-Link, nur Geräte im Netzwerk);
  - „Meine Codex-Cloud-Aufgaben zählen“: die Zahl der Codex-Cloud-Aufgaben, alle 30 Minuten von
    chatgpt.com mit der ChatGPT-Anmeldung von Codex CLI (nur IDs, Zeiten und Status);
  - „Nach neuen Versionen suchen“: einmal am Tag die öffentliche Release-API von GitHub. Es
    erscheint nur ein Link zur Release-Seite; nichts wird heruntergeladen oder installiert.
- **Nur lesender Zugriff auf Ihre Werkzeuge.** Dateien und Datenbanken anderer Werkzeuge werden
  nur lesend geöffnet. Ausnahmen sind der Statuszeilen-Helfer und die MCP-Installation; beide
  geschehen erst, wenn Sie nach Ansicht der Änderung auf „Installieren“ klicken. Vorher wird
  eine Sicherung angelegt, und „Deinstallieren“ stellt sie exakt wieder her.
- **Keine Texte von Anfragen oder Antworten.** Die Parser speichern nur Zahlen, Modell-IDs,
  Zeitstempel, Sitzungs-IDs und Projektpfade, dazu Tool-Namen, die Pfade gelesener oder
  bearbeiteter Dateien sowie Namen und Größen geladener Anweisungsdateien, MCP-Server und Skills
  (nie deren Inhalt).
- **Keine gespeicherten Anmeldetokens.** Die Abfrage der Claude-Limits liest das Token von Claude
  Code erst bei der Anfrage, hält es nur im Speicher und erneuert oder schreibt es nie.

## Unterstützte Werkzeuge

| Werkzeug | Status | Herkunft der Daten |
| --- | --- | --- |
| Claude Code | stabil | `~/.claude/projects/**/*.jsonl` (`CLAUDE_CONFIG_DIR`) |
| Codex CLI | stabil | `~/.codex/sessions/**/rollout-*.jsonl` (`CODEX_HOME`) |
| Gemini CLI | stabil | `~/.gemini/tmp/*/chats/*.json` |
| Google Antigravity | Beta | `~/.gemini/antigravity*/conversations/**/*.db` |
| Claude-Code-Cloud-Sitzungen | Beta | Sessions-API von Anthropic mit der Anmeldung von Claude Code (standardmäßig an) |
| Codex-Cloud-Aufgaben | Beta | Aufgabenzahl von chatgpt.com mit der Anmeldung von Codex (Opt-in) |
| Ollama, LM Studio | Beta | keine Protokolle: Zähl-Proxy auf 127.0.0.1 (Opt-in) |
| Cursor | stabil | CSV-Export von cursor.com (Settings → Usage) |
| GitHub Copilot | stabil | `~/.copilot/session-store.db`, OTEL-Export |
| Cline / Roo Code / Kilo Code | stabil | VS Code `globalStorage/<Erweiterung>/tasks/` |
| Cline CLI, Kilo CLI | stabil | `~/.cline/data/sessions/`, `~/.local/share/kilo/kilo.db` |
| OpenCode | stabil | `~/.local/share/opencode/` |
| Zed Agent, Qwen CLI, Droid, Goose, Kimi | stabil | siehe [docs/data-sources.md](docs/data-sources.md) |
| Grok Build, Amp | Beta | siehe [docs/data-sources.md](docs/data-sources.md) |
| Alles andere | | CSV-/JSON-Import, Dateien von ccusage und Tokscale oder ein [Plugin](docs/plugins.md) |

Unter Windows werden auch laufende WSL-Distributionen durchsucht.

## Installation

Laden Sie die Datei für Ihr System von der Seite
[Releases](https://github.com/the-thomas-studios/myaistats/releases) herunter:

- **Windows:** `…-windows-x64-setup.exe` (Installationsprogramm) oder
  `…-windows-x64-portable.zip`. Entpacken Sie es an einen beliebigen Ort; alle Daten bleiben in
  `.\data`.
- **Linux:** `…-linux-x86_64.AppImage` (`chmod +x`, dann starten; mit `--portable` bleiben die
  Daten neben der Datei) oder `…-linux-amd64.deb`.
- **macOS:** `…-macos.dmg`. Der Build ist noch nicht signiert: Öffnen Sie die App beim ersten
  Mal per Rechtsklick → „Öffnen“.

### Aus dem Quellcode bauen

Sie benötigen Rust (stable), Node.js 22, pnpm und die
[Tauri-Voraussetzungen](https://tauri.app/start/prerequisites/) für Ihr Betriebssystem.

```bash
pnpm install
```

```bash
node scripts/build-sidecar.mjs
```

```bash
pnpm tauri build
```

Für die Entwicklung: `pnpm tauri dev`. Um die Oberfläche in einem normalen Browser mit
synthetischen Daten zu bearbeiten, starten Sie zuerst die Demo-Brücke:

```bash
cargo run -p myaistats-core --example serve -- --demo
```

```bash
pnpm --dir ui dev
```

## Dokumentation (auf Englisch)

- [Datenquellen](docs/data-sources.md): alle Pfade und Formate
- [Preise](docs/pricing.md): Preisliste, Modellzuordnung, Überschreibungen, Stufen
- [Limits und Benachrichtigungen](docs/limits-and-alerts.md): Statuszeilen-Helfer,
  Budgets, Prognose, Anomalien
- [Code und Einsparungen](docs/code-and-savings.md): Git-Verknüpfung, Einsparungen, Tags, Suche,
  Vergleich
- [Agenten und Modelle](docs/agents-and-models.md): Ausgaben nach Aktion, Schleifen, schwere
  Dateien, Fehler, Modelltempo, Kosten pro Zeile, Tarifwahl
- [Effizienz](docs/efficiency.md): Sitzungszustand, Verluste, Kontextgewicht, Komprimierungen,
  Berechtigungen, ungenutzte MCP-Server und Skills, Subagenten-Baum
- [Zeit und Tempo](docs/time-and-pace.md): Wartezeit, Tempo pro Tag, beste Startzeit,
  Vorwarnung vor dem Limit
- [Code und Projekte](docs/code-and-projects.md): Art der Arbeit, Code-Überleben, Kosten nach
  Ordner, Sprachen und Stack
- [Konten](docs/accounts.md): Erkennung, Filter, Namen, Limits pro Konto
- [Lokale Modelle](docs/local-models.md): der Ollama-/LM-Studio-Proxy und die Cloud-Entsprechung
- [Ansicht auf dem Handy](docs/phone.md): Verbinden, was das Handy sieht, Sicherheit
- [Wrapped und Daten](docs/wrapped-and-data.md): Rückblick, Erfolge, Export, Sicherung
- [Berichte und Teilen](docs/reports-and-sharing.md): Wochenbericht, README-Karte, 3D-Stadt,
  ccusage/Tokscale
- [MCP-Server](docs/mcp.md)
- [Quell-Plugins](docs/plugins.md)
- [Portabler Modus und Pakete](docs/portable.md)

## Lizenz

MIT, siehe [LICENSE](LICENSE). Teile sind aus [ccusage](https://github.com/ryoppippi/ccusage) und
[Tokscale](https://github.com/junhoyeo/tokscale) übernommen (beide MIT); siehe
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
