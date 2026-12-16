# Claude Profiles

Een klein Windows-programma om met meerdere accounts in **Claude Desktop** te werken.
Elk account (profiel) heeft een eigen gegevensmap. Claude wordt gestart met `--user-data-dir=<map>`,
zodat elk profiel een eigen login, geschiedenis en instellingen heeft. Meerdere profielen kunnen tegelijk open staan.

> Dit gebruikt een niet-officiële Electron-optie. Een update van Claude kan het in theorie breken.

![Claude Profiles met drie profielen en een draaiende Claude die nog niet is opgeslagen](docs/screenshot-licht.png)

<details>
<summary>Donkere modus</summary>

Het programma volgt de licht/donker-instelling van Windows.

![Claude Profiles in donkere modus](docs/screenshot-donker.png)
</details>

## Installeren

Download `ClaudeProfiles-Setup-<versie>.exe` bij [Releases](https://github.com/ericbruggema/ClaudeProfiles/releases/latest) en voer het uit.

- Geen beheerdersrechten nodig: het installeert in `%LOCALAPPDATA%\Programs\ClaudeProfiles`.
- **Starten met Windows** staat standaard aan (verborgen in het systeemvak). Je kunt het in de installer uitzetten, of later met het vinkje in het programma.
- Verwijderen gaat via *Instellingen → Apps*. Dan wordt ook de autostart verwijderd. Je profielen en Claude-gegevens blijven staan.

Liever zonder installer? Je kunt ook alleen `ClaudeProfiles.exe` downloaden en starten (één bestand van ongeveer 14 MB, er hoeft niets anders geïnstalleerd te worden).

## Updates

Claude Profiles kijkt kort na het starten en daarna twee keer per dag of er op GitHub een nieuwere versie staat.
Is die er, dan zie je een melding bovenin het venster en staat **Bijwerken naar …** in het systeemvakmenu.

![Melding dat er een nieuwe versie is](docs/screenshot-update.png)

- **Bijwerken** laat eerst zien wat er nieuw is. Daarna wordt de installer gedownload en op de achtergrond uitgevoerd.
  Claude Profiles sluit even en start daarna vanzelf opnieuw. Claude zelf blijft draaien, en je profielen,
  instellingen en de keuze voor **Starten met Windows** blijven behouden.
- **Later** verbergt de melding tot de volgende start.
- Er wordt niets over jou of je accounts verstuurd: het is een gewone vraag aan GitHub naar de nieuwste release.
  Zonder internet gebeurt er niets (alleen een regel in het logboek).

## Gebruik

- **Eerste start:** het programma vraagt een naam voor het account dat Claude nu gebruikt en slaat dat op.
- **Kaart per profiel:** groen bolletje = draait, grijs = gesloten. De knoppen zijn iconen; houd de muis erop voor een uitleg.
  - ⚠ **Controles**: verschijnt als een controle iets vindt; klik erop voor de details
  - ▶ **Openen**: start het profiel. Draait het al, dan wordt het **Naar voren** en haalt het het venster naar voren
  - ⇄ **Wisselen**: sluit eerst de andere profielen en opent dan dit profiel
  - ✕ **Sluiten**: sluit Claude voor dit profiel
  - 📁 **Map openen** in Verkenner
  - **⋯ Meer**: hernoemen, snelkoppeling op het bureaublad, controles bekijken, verwijderen (optioneel met de gegevensmap)
- **Onderbalk:**
  - **Account toevoegen**: maakt `%APPDATA%\Claude-<naam>` en opent Claude meteen, zodat je kunt inloggen
  - **Alles controleren** en **Vernieuwen**
  - ⏻ **Starten met Windows** (aan/uit) en ⓘ **Over** (versie, paden en een link naar GitHub)
- **Niet opgeslagen:** draait er een Claude met een map die nog niet in de lijst staat, dan zie je die met een knop **Opslaan**.
- **Systeemvak:**
  - het kruisje verbergt het venster naar het systeemvak
  - rechtsklik op het pictogram om te wisselen (het actieve profiel heeft een vinkje)
  - kies **Afsluiten** in dat menu om het programma echt te stoppen
- **Starten met Windows:** start het programma verborgen in het systeemvak.

## Standaardaccount en Claude-updates

Het account dat Claude gebruikt als je het gewoon start, is het **standaardaccount**. Daarvoor slaat Claude Profiles geen map op.
Het start Claude zonder `--user-data-dir`, zodat Claude zelf bepaalt waar die gegevens staan. Dat is nodig, omdat Claude die map bij updates verplaatst:

| Claude-versie | Map van het standaardaccount |
|---|---|
| Gewone installer | `%APPDATA%\Claude` |
| Oudere Store-versie | `%LOCALAPPDATA%\Packages\Claude_…\LocalCache\Roaming\Claude` |
| Nieuwere Store-versie | `%LOCALAPPDATA%\Claude-Data\claude_…` (in de oude map blijft een bestand `.user-data-left.…` achter) |

Claude Profiles zoekt op al deze plekken en kiest de map die het laatst is gebruikt.
Profielen uit oudere versies van Claude Profiles die nog naar een oude map wijzen, worden bij het starten vanzelf omgezet.

## Controles

De controles draaien vóór het starten en worden ook in de lijst getoond.

| Controle | Bij probleem |
|---|---|
| Claude.exe gevonden: lopend proces, `%LOCALAPPDATA%\AnthropicClaude` of de Store-installatie | fout |
| Unieke naam en unieke map per profiel | fout |
| Map onder `%APPDATA%` (nodig voor Cowork/agent) | waarschuwing |
| Map bestaat, inloggegevens aanwezig | waarschuwing |
| `claude_desktop_config.json` is geldige JSON | fout |
| MCP-servers: opdracht te vinden en paden in `args` bestaan | waarschuwing |

Bij een fout vraagt het programma of je toch wilt starten.

## Opdrachtregel

Deze opdrachten werken voor snelkoppelingen en scripts; er opent dan geen venster.

```
ClaudeProfiles open   <naam> [--force]
ClaudeProfiles switch <naam> [--force]
ClaudeProfiles close  <naam>
ClaudeProfiles list
ClaudeProfiles check
ClaudeProfiles add    <naam>
ClaudeProfiles save   <naam>
ClaudeProfiles remove <naam> [--delete-data]
ClaudeProfiles log
ClaudeProfiles --tray
```

## Logboek

Fouten en belangrijke acties (starten, wisselen, sluiten, verplaatste mappen, gevonden problemen) worden bijgehouden in
`%APPDATA%\ClaudeProfiles\logs\ClaudeProfiles-<datum>.log`. Er komt één bestand per dag.

Het logboek ruimt zichzelf op, bij het starten en daarna elke dag (ook als het programma wekenlang in het systeemvak draait):
bestanden ouder dan 14 dagen worden verwijderd, en wordt de map groter dan 20 MB, dan gaan de oudste eerst weg.
Het opruimen zelf staat ook in het logboek.

- Open het logboek met de documentknop in de onderbalk, via **Logboek openen** in het systeemvakmenu, of met `ClaudeProfiles log`.
- De knop wordt rood zodra er een fout is gelogd.
- Bij een fout staat de technische uitleg (stack trace) in het logboek. Stuur die mee als je een probleem meldt.
- Het logboek zegt ook altijd waarom Claude Profiles stopte:
  - **Afsluiten** via het menu, of Windows dat afsluit of waarbij je je afmeldt: een gewone regel.
  - **Crash**: een foutregel met de foutcode en waar het gebeurde. Bij een fout in het venster zie je ook een melding,
    en stopt het programma netjes in plaats van vast te lopen.
  - **Geforceerd beëindigd** (Taakbeheer, taskkill) of stil gecrasht: bij de volgende start een waarschuwing met het tijdstip.

## Instellingen

De instellingen staan in `%APPDATA%\ClaudeProfiles\profiles.json`. Wordt Claude niet gevonden, vul dan `"claudeExe"` in:

```json
{
  "claudeExe": "C:\\Users\\jij\\AppData\\Local\\AnthropicClaude\\claude.exe",
  "profiles": [ { "name": "Werk", "dataDir": "%APPDATA%\\Claude" } ]
}
```

## Zelf bouwen

Claude Profiles is geschreven in [Rust](https://www.rust-lang.org/), met [Slint](https://slint.dev/) (Fluent-stijl) voor het venster.
Versie 2.x was een C#/.NET-programma; die code staat nog in de git-geschiedenis (tag `v2.3.0`).

Hiervoor heb je Rust (stable, `x86_64-pc-windows-msvc`) en [Inno Setup 6](https://jrsoftware.org/isinfo.php) nodig.

```
.\build.ps1
```

Dit maakt `publish\ClaudeProfiles.exe` en `dist\ClaudeProfiles-Setup-<versie>.exe`. De versie komt uit `Cargo.toml`.

| Map/bestand | Inhoud |
|---|---|
| `src/main.rs` | Start: opdrachtregel of venster, één venster tegelijk |
| `src/ui.rs`, `ui/app.slint` | Venster, kaarten, dialoogvensters |
| `src/tray.rs` | Pictogram en menu in het systeemvak |
| `src/claude.rs` | Claude vinden, starten en sluiten; de standaardmap van Claude bepalen |
| `src/store.rs` | `profiles.json` lezen en opslaan, oude profielen omzetten |
| `src/checks.rs` | Controles per profiel |
| `src/actions.rs` | Toevoegen, hernoemen, verwijderen, snelkoppeling, starten met Windows |
| `src/cli.rs` | Opdrachtregel |
| `src/log.rs` | Logboek en opruimen |
| `src/update.rs` | Zoeken naar updates, downloaden en installeren |
| `installer/ClaudeProfiles.iss` | Installer (Inno Setup) |

Schermafbeeldingen voor deze README maak je met verzonnen profielen: start het programma met de omgevingsvariabele
`CLAUDE_PROFILES_DEMO=light` of `CLAUDE_PROFILES_DEMO=dark` (met `,update` erachter staat ook de updatemelding in beeld).
Je eigen gegevens worden dan niet gelezen of gewijzigd.

Testen zonder je eigen kopie te storen: met `CLAUDE_PROFILES_HOME=<map>` gebruikt het programma die map voor
`profiles.json` en het logboek, en draait het los van de gewone Claude Profiles. `CLAUDE_PROFILES_TEST_CRASH=native`
of `=panic` laat het 3 seconden na de start expres crashen, om de foutafhandeling te controleren.
`CLAUDE_PROFILES_TEST_VERSION=3.0.0` laat het programma doen alsof het die versie is, om de updatemelding te testen.
Een testkopie (met `CLAUDE_PROFILES_HOME`) downloadt de update wel, maar installeert hem nooit.
