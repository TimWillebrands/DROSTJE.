![DROSTJE. — het stuurhuis voor lokale coding agents](assets/drostje-readme-header.webp)

# DROSTJE.

*Het stuurhuis voor agents op je eigen machines.*

Zet coding agents aan het werk op je eigen repo’s. Schrijf je prompts in Neovim, volg wat er gebeurt en bekijk de wijzigingen naast het gesprek. Voor grotere klussen start je een run met de Compliance Software Factory.

DROSTJE. werkt met OMP, Pi, Claude Code, Codex, OpenCode en Antigravity. Je gebruikt je eigen tools, accounts en rechten, op macOS of Linux.

Een **drost** hield vroeger de boel draaiende als de baas er even niet was. Hier bepaal jij wat er moet gebeuren en houd je zicht op het werk.

[Aan de slag](#aan-de-slag) · [Je werkplek](#je-werkplek) · [Sneltoetsen](#sneltoetsen) · [Samenwerken](#samenwerken) · [Telefoon](#meekijken-op-je-telefoon) · [Hulp](#als-iets-niet-lukt) · [Ontwikkelen](#ontwikkelen)

## Aan de slag

Je hebt [Neovim](https://neovim.io) 0.12+, Git en minstens één ingelogde coding agent nodig. Voor Factory-runs heb je ook de Factory CLI, Docker en de agent-image nodig.

De desktop-app bouw je voorlopig zelf. Installeer Rust stable, Zig 0.17, CMake, pkg-config, Python 3 en make. Op macOS heb je de Xcode-tools nodig; op Linux Wayland/EGL/OpenGL, fontconfig, libxml2 en libc++ van LLVM 21 of nieuwer.

```sh
./install.sh
```

Op macOS verschijnt **DROSTJE.app** in Applications. Op Linux komt de app onder `~/.local`, met een item in je applicatiemenu. De eerste build duurt even: Ghostty en Servo worden meegebouwd. Daarna wordt de buildcache gebruikt.

De macOS-app is ongesigneerd. Linux is getest op Arch met COSMIC/Wayland; de terminal ondersteunt geen X11.

Ontbreekt er een tool? **Settings → Tools** laat zien wat er nodig is en waar DROSTJE. zoekt. Installeren en inloggen doe je zelf.

### Je eerste Conversation

Kies bij de eerste start **Standard** om meteen te typen of **Vim** om met Vim-modi te werken. Je kunt later wisselen in Settings.

1. Kies **Add project…** en open een Git-repo.
2. Klik op de **+** naast het project en kies een agent. Met `Cmd-N` start je de standaardagent van het project.
3. Typ je prompt in de composer. Return maakt een nieuwe regel en `Cmd-Return` verstuurt je prompt.
4. Volg de antwoorden en toolkaarten. In **Changes** zie je ondertussen wat er in je werkboom verandert.
5. Beantwoord vragen op de pagina boven de composer. Toestemming voor een opdracht geef je apart op de kaart van de agent.
6. Klaar om iets vast te leggen? **Commit…** boven de diff opent het commitformulier.

`Cmd-.` onderbreekt een turn. Met `Cmd-Shift-P` open je de command palette: daar vind je alle opdrachten en hun sneltoetsen.

## Je werkplek

Links staan je projecten en threads, in het midden je open tabs. Rechts heeft iedere thread een eigen zijbalk met onder andere **Changes**, **Terminal** en **Browser**. Sleep tabs naast of onder elkaar om de indeling aan te passen.

Een **Conversation** is een gesprek met een agent. Een **Thread** is zo’n Conversation of een Factory thread. Met **Spaces** groepeer je projecten en threads per klus; iedere Space onthoudt zijn eigen tabs en indeling.

### Interactieve pagina’s

DROSTJE. vraagt de agent om korte antwoorden, losse commando’s, voortgang en eenvoudige vragen als tekst te sturen. Voor visualisaties, opgemaakte rapporten, vergelijkingen en vragenlijsten kan de agent zelf een HTML-pagina maken in de ingebouwde browser. Bij een keuze kun je bijvoorbeeld twee ontwerpen naast elkaar bekijken, een instelling uitproberen of wijzigingen per bestand beoordelen. De agent kan dezelfde pagina bijwerken terwijl je invoer blijft staan.

Een pagina met vragen verschijnt boven de composer. Met **Focus artifact above the prompt** in de command palette ga je er met het toetsenbord naartoe. Gebruik Tab en Shift-Tab om binnen de pagina te bewegen en Return om te kiezen. Met `Cmd-Escape` ga je terug naar de kop van de pagina. In een formulier met één verzendknop werkt ook `Cmd-Return`. Je antwoord gaat naar dezelfde Conversation en je Draft blijft staan. De agent kan de pagina daarna als **Answered** inklappen. Je kunt haar in het gesprek weer openen.

Pagina’s kunnen scripts uitvoeren en het netwerk gebruiken. Vul er geen wachtwoorden of sleutels in. Bij een onduidelijke verzendstatus controleer je eerst het gesprek. Na herladen kunnen invoer en tussentijdse updates weg zijn.

### Prompts, bestanden en terminals

De composer bewaart je concept, de **Draft**. In de Vim-stand werkt Neovim met modi, registers en undo. `:q`, `:wq` of `ZZ` verlaat dan de editor; je concept blijft staan. Plak afbeeldingen met `Cmd-V` of sleep bestanden in het gesprek.

Concepten worden bewaard als je de editor of een veld verlaat, van thread wisselt of iets bevestigt. Tijdens het typen is er geen opslagtimer. Bij een crash kun je daardoor de laatste onopgeslagen tekst verliezen.

Open een bestand door op een pad in het gesprek te klikken, of gebruik `Cmd-Alt-O`. Het opent in een Neovim-tab met je eigen config en plugins. De ingebouwde Ghostty-terminal gebruikt je eigen shell.

In **Changes** bekijk je de diff inline of naast elkaar; `s` wisselt de weergave. Druk op Return op een bestandskop om het bestand in de geïntegreerde Neovim te openen, of op een regel om daar verder te lezen. Met **Reviewed** of `r` markeer je het huidige bestand als nagekeken: de diff klapt dicht, maar de bestandskop blijft staan. Haal het vinkje weg om de diff weer te zien. Verandert de diff, dan klapt het bestand vanzelf weer open.

Terminaltabs blijven draaien als je van thread wisselt, maar beginnen na een app-herstart opnieuw.

### Cootje mode

Typ `/cootje-mode` met je opdracht in de composer, bijvoorbeeld `/cootje-mode Zoek uit waarom de export vastloopt. Wijzig nog niets.` De agent kiest een aanpak voor die ene Turn. Cootje mode is gebaseerd op [pstack](https://github.com/cursor/plugins/tree/main/pstack) en werkt met alle zes de agents zonder extra installatie.

Typ `/cootje-mode` zonder opdracht voor de lijst of `/cootje-mode:` om zelf een aanpak te kiezen. Bij een naamconflict krijgt de opdracht van de agent voorrang.

**Cootje mode instellen**

- Typ `/cootje-mode:setup` in de composer. De agent opent een wizard. Kies een profiel (kwaliteit, balans of zuinig) en pas per rol de agent, het model en het redeneerniveau aan. Controleer je keuzes en gebruik ze alleen in deze Conversation of sla ze op in de bestaande projectinstructies. Je kunt ook annuleren. De wizard wijzigt je Settings niet.
- Open het commandopalet met `Cmd-Shift-P`, typ `cootje-setup` en druk op Return. In **Settings → Cootje mode** zet je de opdrachten aan of uit en kies je wanneer de agent werk verdeelt. Je kiest ook welke harnesses je voor uitvoering en beoordeling verkiest. Dat geeft de agent geen extra rechten.

**Opdrachten**

- `/cootje-mode:help` helpt je kiezen. Met `/cootje-mode:how` volg je een codepad.
- Met `/cootje-mode:arena` vergelijk je oplossingen voor dezelfde vraag. Met `/cootje-mode:swarm` verdeel je het werk in onafhankelijke delen. Met `/cootje-mode:eval` vergelijk je hoe agents dezelfde opdrachten uitvoeren.
- Bij een bug toont de agent eerst het probleem aan en herhaalt na de reparatie dezelfde handeling. Met `/cootje-mode:tdd` begin je met een falende test. Bij `/cootje-mode:interrogate` controleert de hoofdagent de bevindingen van de beoordelaars door de fout zelf te reproduceren.
- `/cootje-mode:verify Maak een herhaalbare controle voor het exporteren van een leeg rapport.` De agent bedient de toepassing en legt per functie vast hoe je het resultaat controleert. Met `/cootje-mode:maintain-verification` toets je die controles aan de huidige code en het gedrag van de toepassing.
- `/cootje-mode:formal Onderzoek of een late bevestiging na een herstart tot een dubbele verzending kan leiden.` De agent toetst één eigenschap en gaat na of de controle een opzettelijk ingebouwde fout ontdekt. Met `/cootje-mode:maintain-formal` toets je het model of bewijs opnieuw na een wijziging. Met `/cootje-mode:statechart` bekijk je de toestanden of bewijsstappen.

De agent meldt welke controles lukten en welke niet. DROSTJE. installeert zelf geen verificatiegereedschap. Een begrensde controle doet alleen uitspraken over de onderzochte gevallen.

Wil je Cootje mode vergelijken met de standaardwerkwijze? Voer `DROSTJE_EVAL_OMP="$(command -v omp)" cargo test -p drostje --lib pstack_live_agent_outcomes -- --ignored --nocapture` uit. De proef vereist Python 3 en start vier mogelijk betaalde OMP-beurten met je standaardmodel in tijdelijke mappen. Met en zonder Cootje mode beoordeelt de agent dezelfde grensfout eerst zonder wijzigingen en repareert die in een aparte beurt. De gewone tests doen geen betaalde oproepen.

Een lokale Conversation vormt automatisch een inklapbare groep met haar Subagents in de zijbalk. Elk van die Subagents kan privé met de hoofdthread communiceren, niet met andere Subagents. Onder **Agents** volg je hun werk en lees je de groepsberichten. Rapporten en vervolgopdrachten kunnen betaalde beurten starten. Alleen voor communicatie tussen hoofdthreads moet je via **Join** deelnemen aan het Space-netwerk. **Leave** stopt die communicatie, niet de eigen groep.

Is Claude Code de hoofdagent? Zodra die vrij is, krijgt hij een melding met de uitkomst van de afgeronde Subagents. Hij kan de rapporten via de berichtgeschiedenis ophalen. **Delivered** betekent dat Claude Code de melding heeft aangenomen, niet dat de agent de rapporten al heeft gelezen. Voor gewone berichten blijft het ontvangstbeleid van Claude Code gelden.

### Agents en worktrees

Je kiest de agent per Conversation. Het model, de effort en de toestemmingsmodus staan onderaan de composer; de beschikbare keuzes verschillen per agent. Bij heropenen hervat de agent zijn eigen sessie.

Wil je agents tegelijk laten werken? **New conversation in new worktree…** (`Cmd-Alt-N`) geeft een Conversation een eigen Git-werkboom en branch. Met `Cmd-N` vanuit die Conversation deel je dezelfde worktree.

Onder de composer zie je de werkruimte en branch. Daar kun je ook van branch wisselen, zolang er geen turn loopt en de werkboom schoon is. Een worktree wordt pas vanzelf opgeruimd als alle threads gearchiveerd zijn en hij schoon en gemerged is.

Worktrees die je buiten DROSTJE. hebt gemaakt, bijvoorbeeld met `git worktree add` of een ander agent-programma, vind je in hetzelfde menu onder **Other worktrees**. DROSTJE. ruimt zo'n worktree nooit vanzelf op en hernoemt zijn branch niet. Met **Remove worktree** verwijder je hem zelf; de branch blijft dan bestaan.

### Een PR toelichten in SEINTJE.

Geef je eigen Conversation een MCP-server voor een gewone Azure DevOps-PR.
Je moet reviewer zijn in de SEINTJE-werkruimte. Maak in **Agent access** een
kort geldige sleutel met **Ask before changes**. Geef alleen dit serverproces
`SEINTJE_MCP_URL` (de volledige HTTPS-URL van `/v1/mcp`) en
`SEINTJE_MCP_TOKEN` (via de geheime opslag van je harness). Gebruik per
wijziging een eigen privémap buiten de Project-map, bijvoorbeeld met `mktemp -d`.
Configureer in je harness deze stdio-server:

```sh
python3 /pad/naar/drost/tools/feedback/mcp_server.py --review-board /pad/naar/privémap
```

Vraag in de Conversation om `review_board_guide` te lezen en tijdens het werk
met `capture_review_evidence` alleen gekozen testresultaten en beslissingen
vast te leggen. Bewaar een schermafbeelding uit de browser of een korte opname
in de privémap en geef de bestandsnaam mee (`screenshot`: PNG/JPEG,
`recording`: WebM/MP4). Controleer eerst of er geen gevoelige gegevens in
beeld zijn. Via `list_review_evidence` kun je later verdergaan.

Laat de agent de gekozen verwijzingen in een walkthrough opnemen.
`validate_review_board` stuurt de selectie al naar SEINTJE om de codeverwijzingen
op de actuele PR-versie te controleren. Het gesprek zelf gaat niet mee.
`publish_review_board` vraagt je eerst om goedkeuring in **Agent access**.
Bekijk daar ook de beelden. Er start geen extra agent en de PR verandert niet.
Bewaar de bestanden ongewijzigd tot de aanvraag is verstuurd en verwijder
daarna de privémap als je die niet meer nodig hebt.

### Factory

Een Factory thread start een run voor een Azure DevOps User Story of een PRD/issues-map. **Check readiness** controleert of alles klaarstaat; **Start run** start het werk. Daarna volg je de events en resultaten in de thread.

Een nieuwe poging begint in een nieuwe Factory thread. Factory-processen draaien door als je DROSTJE. sluit. Ontbreekt een afsluitend resultaat, dan blijft de uitkomst **Unknown**; exitcode 0 alleen is geen bewijs dat de run geslaagd is.

### Je eigen indeling en uiterlijk

Wissel van Space via de kiezer linksboven, `Cmd-Alt-]` / `Cmd-Alt-[` of een horizontale tweevingerveeg boven Projects. Lopende agents werken verder. Threads en projecten kun je via **Move … to space…** verplaatsen.

In **Settings → General → Appearance** kies je System, Light of Dark en een thema: Delft, Ink, Cootje of GPUI Kit Default. **Customize theme…** past accentkleur en papierkorrel aan, met directe preview. De prompteditor volgt het thema mee.

Eigen thema’s kun je als GPUI Kit ThemeSet-JSON in de map `themes` van je datamap zetten. Wijzigingen worden direct geladen. De lettertypes en hun licenties staan in [assets/fonts](assets/fonts).

## Sneltoetsen

`Cmd` betekent Command op macOS en Control op Linux; `Alt` is Option. Op Linux gebruik je `Ctrl-Shift-W` om een tab te sluiten en `Ctrl-Shift-V` om te plakken, zodat de gebruikelijke editortoetsen vrij blijven.

| Toets | Wat je ermee doet |
|---|---|
| `Cmd-Shift-P` | Command palette openen |
| `Cmd-N` / `Cmd-Shift-N` | Nieuwe Conversation / Factory thread |
| `Cmd-Alt-N` | Nieuwe Conversation in een eigen worktree |
| `Cmd-Return` / `Cmd-.` | Prompt versturen / turn onderbreken |
| `Cmd-Alt-T` / `Cmd-Alt-O` | Terminal / bestand in Neovim openen |
| `Cmd-B` / `Cmd-J` | Projecten / zijbalk tonen of verbergen |
| `Cmd-Alt-h/j/k/l` | Naar het paneel in die richting |
| `Ctrl-Tab` / `Ctrl-Shift-Tab` | Volgende / vorige tab |
| `Cmd-W` | Tab sluiten; de thread blijft bewaard |
| `Cmd-,` | Settings openen |

In lijsten werken `j`/`k` en de pijltjes, `gg`/`G` gaat naar begin of eind en Return opent je keuze. In Projects klappen `h`/`l` een project in en uit; `/` zoekt. In de Conversation spring je met `i` naar de composer.

## Samenwerken

### Agents onderling

Via **Join** in de tab **Agents** laat je een Conversation meedoen aan het netwerk van zijn Space. Agents kunnen elkaar dan vinden en berichten sturen. Met **Leave** trek je dat weer in.

Een bericht kan een wachtende agent aan het werk zetten en dus providerkosten maken. Na een app-herstart of reconnect staat ontvangst op pauze tot je **Resume** kiest.

Berichten delen geen geschiedenis, concepten of rechten. **Delivered** betekent dat de agent het bericht heeft geaccepteerd, niet dat hij het al heeft gelezen of uitgevoerd. **Failed** en **Unknown** worden nooit vanzelf opnieuw verstuurd.

### Browser en interactieve pagina’s

De ingebouwde browser opent websites naast je Conversation. Agents kunnen pagina’s bedienen, screenshots maken en hun eigen webapp testen. Met `Cmd-L` ga je naar de adresbalk; `Cmd-R` herlaadt.

Na een herstart laadt een bewaarde browserpagina pas wanneer je haar bekijkt of een agent haar gebruikt. Je hoeft geen andere pagina te sluiten om een nieuwe te openen. Een verborgen pagina die al geladen is, behoudt tijdens de sessie ook niet-verstuurde invoer.

Browserpagina’s hebben JavaScript en netwerktoegang met de rechten van de app. Servo draait in hetzelfde proces; een browsercrash kan dus de hele app sluiten. WebGL, downloads en extensies worden niet ondersteund.

### GitHub Issues en Azure Boards

Open **Issues** via het Project-menu of commandopalet om issues te beheren en aan Threads te koppelen. In Azure Boards filter je op **Current sprint** of kies je **Current sprint first** om ook de rest te zien. Stel zo nodig een andere tracker of een ander team in via **Change tracker…**.

Open **Issues** in de zijbalk van een Thread om de beschrijving, acceptatiecriteria en reacties te lezen. Ook werkitems van een gekoppeld pull request of een Factory-run verschijnen hier. Kies **Items** (`l`) om gekoppelde en gerelateerde items te bekijken. Ga met `j`/`k` naar een item en druk op Return om het te lezen. Met `h` ga je terug en met `r` vernieuw je het item.

Aanmelden: `gh auth login` voor GitHub, `az login --allow-no-subscriptions` voor Azure Boards.

### Azure DevOps-pull requests

Voor een project met Azure DevOps als origin kan DROSTJE. de pull request bij een worktree-Conversation vinden. De zijbalk krijgt dan een tab **Review**. Hiervoor heb je de `azdo` CLI en een actieve Azure-login nodig.

### Conversations op een Host

Een **Host** is een andere machine waarop je agent draait, bijvoorbeeld een Linux-buildmachine. Je volgt de Conversation vanuit DROSTJE. via de relay **SEINTJE.** De checkout en processen blijven op de Host; Factory blijft lokaal.

Richt de Host in met de [voorbeeldconfiguratie](examples/host/host.json), het [Compose-bestand](examples/host/compose.yml) en de [relay-instellingen](examples/host/relay.env.example). Pas de adressen en projectpaden aan je eigen machines aan.

Maak in SEINTJE aparte machine-tokens voor Host en desktop. De relayconfiguratie gebruikt hun ID’s; de clients gebruiken de tokens zelf. Laat je reverse proxy WebSocket-verbindingen door en gebruik een beveiligde verbinding.

De container bevat Node.js en Pi. Providercredentials voeg je zelf toe; de container draait als UID 1000 en moet bij de checkout en zijn datavolume kunnen. Bewaar dat volume, ook als je de container vervangt.

Koppel de machine in **Settings → Hosts**. Kies daarna **Switch execution Host…** in een nieuwe Conversation, vóór de eerste turn. Changes en bestanden lezen de Host-checkout; lokale terminal-, branch- en commitacties blijven lokaal.

Bij verbindingsverlies maakt een lopende turn zijn werk af. Na een Host-herstart kies je zelf **Reconnect conversation**. SEINTJE kan de doorgestuurde inhoud lezen; gebruik hiervoor vertrouwde machines en aparte tokens.

## Meekijken op je telefoon

Met de Android-app volg je Spaces, Threads en de geopende Conversation, ook onderweg, en stuur je die Conversation een prompt. Vragen van de agent beantwoord je op de computer. De app is er voor arm64-telefoons met Android 11 of nieuwer.

1. Vul in **Settings → Phones** een ntfy-server in, bijvoorbeeld je SEINTJE of `https://ntfy.sh`. Heeft die een token nodig, dan geef je de naam van de omgevingsvariabele op.
2. Kies **Pair phone…** op de computer en **Scan code** in de app. Scan de QR-code en vergelijk het getal van zes cijfers. Klopt het, kies dan **Allow phone**. De code is vijf minuten geldig.
3. Open een Conversation op je telefoon. Je ziet de laatste berichten, ook als de Conversation op de computer nog niet open stond, en leest live mee. Als DROSTJE. uitstaat, zie je de laatst bekende stand. Oudere berichten blijven op de computer.
4. Typ onderaan een prompt en tik op de verzendknop. De computer start dan een Turn, net alsof je hem daar verstuurde. Werkt de agent nog, wacht hij op een antwoord of is de Conversation niet verbonden, dan zegt de app waarom verzenden nu niet kan. Krijgt de telefoon binnen een minuut geen bevestiging, dan meldt hij dat; kijk dan eerst in de Conversation voordat je opnieuw verstuurt. Een prompt die later dan twee minuten na verzenden aankomt, start niets.

De app neemt het thema van de computer over: Delft, Ink, Cootje of je eigen thema, met accentkleur en papierkorrel. Kies je in **Settings → General → Appearance** voor System, dan volgt de telefoon zijn eigen lichte of donkere stand. Zolang de telefoon nog niet gekoppeld is, gebruikt hij Delft.

Ontkoppelen kan op de telefoon via **Unpair this phone** of op de computer via **Settings → Phones → Remove phone…**. Berichten zijn end-to-end versleuteld; de server ziet alleen versleutelde gegevens en willekeurige topicnamen.

## Als iets niet lukt

| Wat je tegenkomt | Waar je kunt kijken |
|---|---|
| Neovim-fout in de composer | Controleer Neovim 0.12+ in Settings → Tools, kies daarna **Restart Neovim editor**. **Copy draft recovery** helpt je concept terug te halen. |
| Agent ontbreekt | Installeer de agent, log ermee in en controleer het pad in Settings → Tools. |
| Changes blijft leeg | Controleer of de map een Git-repo is en kies **Refresh conversation changes** in de palette. |
| Factory-run start niet | **Check readiness** toont wat er ontbreekt. |
| Geen pull-requestinfo | Controleer je Azure-login en Settings → Tools → Diagnostics. |
| Agentnetwerk levert niet af | Kies na een herstart **Resume** in de tab Agents. |
| Er draait al een instantie | Sluit de andere DROSTJE. die dezelfde datamap gebruikt. |

Op macOS houdt DROSTJE. je machine wakker zolang een turn of Factory-run loopt. Je kunt het scherm vergrendelen met `Control-Cmd-Q`. Uitloggen, de klep sluiten of handmatig laten sluimeren stopt dat doorwerken wel.

Je gegevens staan op macOS in `~/Library/Application Support/Drostje` en op Linux standaard in `~/.local/share/drostje`. Projecten, threads, concepten en instellingen worden lokaal bewaard. Archiveren verwijdert niets.

## Ontwikkelen

Begin bij [AGENTS.md](AGENTS.md) voor de werkafspraken, [CODING_STANDARDS.md](CODING_STANDARDS.md) voor de code en [CONTEXT.md](CONTEXT.md) voor de termen. Voor UI-werk is er de [UI-handleiding](docs/agents/ui.md).

De desktop-app staat in `src/`; de afzonderlijke onderdelen hebben een eigen crate onder `crates/`. De Android-app staat in `mobile/`. Native patches staan in `vendor/`, met uitleg in [vendor/README.md](vendor/README.md).

```sh
cargo run
cargo check --all-targets
cargo test
cargo clippy --all-targets
```

Formatteer alleen aangeraakte Rust-bestanden met `rustfmt --edition 2024`. Tests doen geen betaalde provider-calls. Voor een aparte testinstallatie kun je met `DROSTJE_DATA_DIR` een andere datamap kiezen.

### Android bouwen en uitbrengen

`bash mobile/build.sh` bouwt een debug-APK. Benodigdheden, bestandspaden en de eenmalige signingconfiguratie staan bij het script:

```sh
bash mobile/build.sh --help
```

De [release-workflow](.github/workflows/android-release.yml) maakt bij een tag zoals `android-v0.1.0` een ondertekende APK met controlesom en release notes. Een tag zoals `android-v0.1.0-rc.1` maakt een prerelease.

<details>
<summary>Extra tests en desktop-QA</summary>

Host, terminal en browser-tools:

```sh
cargo check -p drostje-remote --bin drostje-host
cargo test -p drostje-remote
cargo test -p ghostty-terminal
node --test assets/browser-tools/peer.test.mjs
```

Neovim, rendering en browser:

```sh
cargo test -p drostje-neovim --test neovim_runtime -- --ignored --nocapture
cargo test --features runtime-qa --test markdown_rendering --test job_notices
cargo test --features runtime-qa --test servo_rendering --test servo_workspace
```

Desktop-QA opent echte vensters en processen. Gebruik daarvoor altijd een tijdelijke repo:

```sh
FX=$(mktemp -d) && mkdir "$FX/target-repo" && cd "$FX/target-repo" \
  && git init -q && printf 'before\n' > notes.txt \
  && git add notes.txt && git commit -qm init && cd -
export DROSTJE_RUNTIME_FIXTURE="$FX"
export RUST_MIN_STACK=8388608
cargo test -p drostje --features runtime-qa --lib <testnaam> -- --ignored --nocapture --test-threads=1
```

De scenario’s staan als genegeerde tests in `src/ui/runtime_qa/` en `tests/`. Hun `ignore`-reden vermeldt eventuele extra vereisten. De grotere stack hierboven is nodig voor diepe debug-scenario’s.

Met `python3 tools/feedback/scenario.py record <exacte-libtestnaam>` bewaar je het resultaat in de Git-map van de huidige worktree. Voeg `--runtime-qa` toe voor een genegeerde desktoptest met een eigen tijdelijke repo. Met `compare <testnaam> <basis-worktree> <nieuwe-worktree> --assertion <bestand.rs:regel>` controleer je of dezelfde assertie eerst faalt en daarna de test slaagt; het bestand met de assertie moet identiek zijn. De looptijd omvat ook compilatie.

`python3 tools/feedback/evidence.py run_list` toont de laatste 32 runs; `run_summary <id>`, `run_events <id>` en `run_metrics` lezen dezelfde gegevens. Start voor MCP `python3 tools/feedback/mcp_server.py` via stdio vanuit de gewenste worktree. Voor analyse over meerdere worktrees schrijft `evidence.py export_runs` alle runs als NDJSON naar stdout; DuckDB kan deze bestanden samen lezen met `read_ndjson_auto('runs-*.ndjson')`.

Android-schermtests op macOS:

```sh
cd mobile
DROSTJE_PHONE_SHOTS=/tmp/shots cargo test --test screens
```

Dit schrijft per toestand een licht en donker beeld. Met `DROSTJE_QA_SCREENSHOTS` kun je ook desktoptests die screenshots ondersteunen een uitvoermap geven.

### Tekst en HTML testen met een echt model

Op macOS kun je dezelfde opdrachten in verschillende builds vergelijken. Bekijk eerst de prompts zonder een model te starten.

```sh
python3 tools/feedback/interaction.py command short simple report visual open question
```

Met `--live` stuur je per gekozen opdracht één prompt via je eigen Codex-installatie. Dit kan geld of quotum kosten. Je hebt ook Git en Neovim nodig. De test maakt per opdracht een tijdelijke Git-repo en een eigen gegevensmap voor DROSTJE. Hij opent de desktop buiten beeld, verstuurt de Draft via Neovim en legt het resultaat vast met de ingebouwde browser.

```sh
python3 tools/feedback/interaction.py --live command question report
```

Kies eventueel een model en denkniveau met `--model` en `--effort`. Zonder die opties gelden de standaardinstellingen van Codex. Met `--read-only` test je de modus alleen-lezen. Bij een toestemmingsvraag of onduidelijke afloop stopt de reeks. De test geeft zelf geen antwoord en verstuurt niets opnieuw.

De uitvoer vermeldt voor elke opdracht de tijdelijke map met `request.json`, `report.json` en `window.png`. Vergelijk de antwoordvorm, de tijd vanaf verzending en het aantal uitvoertokens. Een afwijkende antwoordvorm geeft een foutcode. Beoordeel zelf de inhoud en de bediening. Bij `open` vraagt de prompt om herbruikbare hulp bij poortconflicten en kiest het model zelf de vorm. Controleer of de agent uit zichzelf een interactieve pagina maakt.

</details>
