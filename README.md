# Claude Profiles

Een klein Windows-programma om met meerdere accounts in **Claude Desktop** te werken.
Elk account (profiel) heeft een eigen gegevensmap. Claude wordt gestart met `--user-data-dir=<map>`,
zodat elk profiel een eigen login, geschiedenis en instellingen heeft. Meerdere profielen kunnen tegelijk open staan.

> Dit gebruikt een niet-officiële Electron-optie. Een update van Claude kan het in theorie breken.

> [!WARNING]
> **Gebruik op eigen risico. Maak altijd eerst zelf een back-up.**
> Claude Profiles is een hulpmiddel van een gebruiker, geen product van Anthropic, en wordt geleverd zonder enige garantie.
> Vooral **werkmap verplaatsen**, **back-up terugzetten** en **ruimte vrijmaken** kopiëren, overschrijven en verwijderen
> bestanden. Ze zijn zorgvuldig gemaakt en getest, maar fouten, een volle schijf, een wegvallende NAS of een stroomstoring
> kunnen gegevens kosten. Kopieer je projecten en je Claude-gegevens daarom eerst zelf naar een veilige plek
> (een andere schijf, je NAS of een cloudmap) voordat je deze functies gebruikt. De ingebouwde back-up is een hulpmiddel,
> geen vervanging voor je eigen back-up.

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
  - **⋯ Meer**: hernoemen, snelkoppeling op het bureaublad, controles bekijken, **werkmap verplaatsen**, **back-up maken**,
    **back-up terugzetten**, **ruimte vrijmaken**, verwijderen (optioneel met de gegevensmap). Zie [Werkmap, back-ups en ruimte](#werkmap-back-ups-en-ruimte).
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

## Werkmap, back-ups en ruimte

De **werkmap** is de map waarin Claude (Cowork, Claude Code) je projecten maakt, bijvoorbeeld
`C:\Users\<jij>\Desktop\Claude-Werk`. Je stelt hem in Claude in; Claude Profiles leest hem per profiel uit.
De gegevens van Claude zelf (login, gesprekken) staan daar los van.

> [!CAUTION]
> **Maak eerst zelf een back-up van je werkmap en Claude-gegevens, en controleer die.** Alles hieronder gebruik je op
> eigen risico; de functies kopiëren, overschrijven en verwijderen bestanden. Zie de waarschuwing bovenaan.

### Werkmap verplaatsen

Handig als je C-schijf vol raakt: verplaats de projecten naar een andere schijf of je NAS.

![Werkmap verplaatsen](docs/screenshot-verplaatsen.png)

1. Kies **⋯ Meer → Werkmap verplaatsen…** en de nieuwe plek. Is die map leeg, dan wordt hij de werkmap;
   anders komt er een submap met dezelfde naam in.
2. Je ziet wat er gebeurt, hoe groot het is en of er genoeg ruimte is. Kies of de **bouwbestanden** mee moeten
   (`target`, `node_modules`, `build`, `.gradle`, `bin`/`obj` …; vaak verreweg het grootste deel). Zonder gaat het veel sneller;
   ze worden bij de volgende build opnieuw gemaakt.
3. Claude voor dat profiel sluit. Alles wordt gekopieerd (met voortgang en een knop **Stoppen**) en daarna gecontroleerd.
4. Pas dan worden de verwijzingen in Claude aangepast, zodat alles blijft werken:
   - de werkmap, vertrouwde en vastgezette mappen in de instellingen van Claude;
   - de lijst met sessies en de git-controlepunten;
   - de geschiedenis en het geheugen van Claude Code (`%USERPROFILE%\.claude\projects`) en `.claude.json`;
   - git-worktrees (met `git worktree repair`).
   Van elk aangepast bestand blijft een kopie in `%APPDATA%\ClaudeProfiles\backups`.
5. Als laatste wordt de oude map verwijderd (als je dat aangevinkt hebt).

Gaat er iets mis of druk je op Stoppen tijdens het kopiëren, dan wordt de kopie weggehaald en is er niets veranderd.

> **NAS of netwerkmap?** Dat kan, maar: bouwen en git zijn daar trager, en als de NAS uit staat of slaapt kan Claude niet
> bij je projecten. Cowork (de virtuele machine van Claude) kan een netwerkmap mogelijk niet gebruiken.
> Een tweede schijf of USB-schijf werkt het best; een NAS is ideaal voor back-ups.

![Voortgang tijdens het verplaatsen](docs/screenshot-voortgang.png)

### Back-up maken en terugzetten

**⋯ Meer → Back-up maken…** maakt één zip-bestand, bijvoorbeeld op je NAS: `Claude-<profiel>-<datum>.zip`. Je kiest wat erin gaat:

- **Claude-gegevens**: login, instellingen en gesprekken. Zonder caches en zonder de virtuele machine (die downloadt Claude
  zelf opnieuw). Claude wordt daarvoor even gesloten en daarna weer gestart.
- **Werkmap**: je projecten, met of zonder bouwbestanden.

**⋯ Meer → Back-up terugzetten…** zet zo'n zip terug in het profiel. De huidige Claude-gegevens worden niet weggegooid
maar hernoemd naar `<map>.voor-herstel-<datum>`; verwijder die zelf als alles goed werkt. In de werkmap worden bestanden
met dezelfde naam overschreven; andere bestanden blijven staan. Zet je een back-up terug in een nieuw, leeg profiel
(eerst **Account toevoegen**), dan heb je een kopie van het oude profiel. Let op: de teruggezette instellingen wijzen
dan naar dezelfde werkmap als het oude profiel; stel in Claude een andere in als je dat niet wilt. De werkmap zelf wordt
alleen teruggezet in de werkmap van het gekozen profiel (of met `--from` op de opdrachtregel).

### Ruimte vrijmaken

**⋯ Meer → Ruimte vrijmaken…** laat zien hoeveel je kunt winnen en verwijdert wat je aanvinkt:

- **Caches van Claude**: maakt Claude zelf opnieuw aan; login en gesprekken blijven.
- **Bouwbestanden in de werkmap**: worden definitief verwijderd en bij de volgende build opnieuw gemaakt
  (`node_modules` met `npm install`). Staat standaard uit.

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
ClaudeProfiles workdir <naam>
ClaudeProfiles move-workdir <naam> <nieuwe plek> [--from <map>] [--with-build-output] [--keep-old] --yes
ClaudeProfiles backup  <naam> <map> [--data-only | --workdir-only] [--with-build-output]
ClaudeProfiles restore <naam> <zip> [--data-only | --workdir-only] [--from <werkmap>] --yes
ClaudeProfiles cleanup <naam> [--build-output] --yes
ClaudeProfiles --tray
```

Zonder `--yes` laten `move-workdir`, `restore` en `cleanup` alleen zien wat ze zouden doen.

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
| `src/workspace.rs` | Werkmap vinden en verplaatsen, verwijzingen in Claude bijwerken |
| `src/backup.rs` | Back-up maken en terugzetten, ruimte vrijmaken |
| `src/files.rs` | Bestanden tellen, bouwbestanden herkennen, kopiëren met voortgang |
| `installer/ClaudeProfiles.iss` | Installer (Inno Setup) |

Schermafbeeldingen voor deze README maak je met verzonnen profielen: start het programma met de omgevingsvariabele
`CLAUDE_PROFILES_DEMO=light` of `CLAUDE_PROFILES_DEMO=dark` (met `,update`, `,move` of `,progress` erachter staat ook de updatemelding, het verplaatsvenster of het voortgangsvenster in beeld).
Je eigen gegevens worden dan niet gelezen of gewijzigd.

Testen zonder je eigen kopie te storen: met `CLAUDE_PROFILES_HOME=<map>` gebruikt het programma die map voor
`profiles.json` en het logboek, en draait het los van de gewone Claude Profiles. `CLAUDE_PROFILES_TEST_CRASH=native`
of `=panic` laat het 3 seconden na de start expres crashen, om de foutafhandeling te controleren.
`CLAUDE_PROFILES_TEST_VERSION=3.0.0` laat het programma doen alsof het die versie is, om de updatemelding te testen.
Een testkopie (met `CLAUDE_PROFILES_HOME`) downloadt de update wel, maar installeert hem nooit.
Zet bij het testen van **werkmap verplaatsen** ook `CLAUDE_CONFIG_DIR=<map>`, zodat de geschiedenis van je echte
Claude Code (`%USERPROFILE%\.claude`) niet wordt aangeraakt.
