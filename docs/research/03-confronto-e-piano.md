# Confronto e piano di lavoro

Data: 13 dicembre 2026, tabella delle funzioni aggiornata il 14 dicembre. Unisce [lo studio su Phone Link](01-microsoft-phone-link.md) e [quello su Apple](02-apple-design.md) con lo stato reale del codice di LinkForge.

## Perché la vecchia interfaccia era difficile da capire

Verificato nel codice di `apps/desktop/ui/src` prima della nuova interfaccia:

| Problema | Dove | Regola violata |
|---|---|---|
| Le voci del menu laterale **non si possono cliccare**: sono testo | `App.tsx`, `rail-nav` | Navigazione chiara |
| Più voci del menu appaiono "attive" insieme | `App.tsx`, `rail-nav` | Un solo elemento selezionato |
| Tutte le sezioni sono in fila in una pagina lunghissima | `App.tsx`, `main` | Rivelazione progressiva |
| Testi da 10 e 11 px | `styles.css`, 11 regole | Minimo Windows 12 px |
| Etichette tutte in maiuscolo | `styles.css`, `.eyebrow` | Maiuscole solo a inizio frase |
| Dati tecnici in primo piano: chiave, UDP, uuid, mTLS | Schede di stato | Parole semplici |
| Solo tema scuro | `styles.css`, `color-scheme` | Seguire il sistema |
| Solo in inglese | Tutta l'interfaccia | Scrivere per tutti |

## Funzioni a confronto

Legenda: ✅ presente e provato, 🧪 scritto ma non ancora provato dal vivo, 🟡 parziale, ❌ assente.

| Funzione | Phone Link | LinkForge | Protocollo già pronto |
|---|---|---|---|
| Schermo del telefono | ✅ modelli selezionati | ✅ | Sì |
| Trascinare file nello specchio | ✅ modelli selezionati | ✅ dal 13 dicembre, arrivano in Download; prima venivano scartati | Sì |
| Pulsanti Indietro, Home, Recenti | ✅ | 🧪 barra sotto lo schermo, più mouse e scorciatoie | Sì |
| Notifiche con risposta | ✅ | ✅ | Sì |
| Cancella tutte, silenzia app | ✅ | 🧪 | Sì |
| Leggere e rispondere agli SMS | ✅ | ✅ | Sì |
| Nuovo messaggio da un contatto | ✅ | 🧪 serve il permesso Contatti | Sì, ricerca contatti aggiunta |
| Foto: vedere e salvare | ✅ | ✅ | Sì |
| File: sfogliare, inviare, rinominare, eliminare | ✅ | ✅ | Sì |
| Batteria, Wi-Fi, suoneria | ✅ | ✅ | Sì |
| Non disturbare e suoneria | ✅ | ✅ | Sì |
| Fai squillare il telefono | Non trovato negli articoli letti | 🧪 | Sì |
| Controlli musicali | ✅ | 🧪 | Sì |
| Aprire una singola app | ✅ modelli selezionati | ✅ sullo schermo duplicato | Sì |
| Cronologia chiamate, chiama, rispondi | ✅ | ✅ provato sull'emulatore con chiamate simulate | Sì |
| Audio delle chiamate sul PC | ✅ Bluetooth | ❌ esiste un modulo non collegato | In parte |
| Appunti condivisi | ✅ con interruttore | ✅ con interruttore; salta i contenuti segnati come segreti | Sì |
| Avvio automatico | Non trovato negli articoli letti | 🟡 incluso nel nuovo installer | Non serve |
| Fotocamera come webcam | ✅ | ❌ | No |
| Hotspot immediato | ✅ marche selezionate | ❌ | No |
| RCS | ✅ alcuni Samsung | ❌ | No |

## Cosa fare, in ordine

1. **Specchio**: file trascinati che arrivano davvero, scorciatoie e comandi visibili, schermo intero, sempre in primo piano.
2. **Nuova interfaccia**: telefono e stato a sinistra, una sezione per volta a destra, tema chiaro e scuro, italiano e inglese, tastiera e lettore schermo.
3. **Stato e comandi rapidi**: batteria, suoneria, Non disturbare, "fai squillare", musica.
4. **App**: elenco e apertura sullo specchio.
5. **Chiamate**: cronologia, chiama, rispondi e rifiuta, con **audio sul telefono**.
6. **Appunti**: interruttore e blocco dei contenuti segnati come sensibili.
7. **Installer** con daemon e avvio automatico.

## Cosa non si può promettere

- **Audio delle chiamate sul PC**: richiede un collegamento Bluetooth vivavoce gestito da Windows. Il modulo `crates/bt-hfp` sa leggere e scrivere quell'audio, ma nessuna parte di LinkForge lo usa e non apre lui il collegamento. Va fatto un prototipo prima di prometterlo.
- **RCS**: Microsoft lo offre solo con Samsung Messages su alcuni modelli. Non ho trovato una strada generale.
- **Hotspot immediato**: anche Microsoft lo limita a marche con accordi specifici.
- **Webcam**: fattibile in linea di principio, ma è un progetto a parte, con un componente Windows dedicato.
- **App in finestre indipendenti**: dipende dalla modalità Pro, che richiede ADB. In modalità base si apre l'app sullo schermo duplicato.

## Regole per la nuova interfaccia

- Testo mai sotto 12 px; corpo a 14-15 px; contrasto almeno 4,5:1.
- Controlli alti almeno 36 px, con 12 px di distanza.
- Ogni icona ha un nome; ogni stato ha testo o forma, non solo il colore.
- Tutto raggiungibile da tastiera: `Ctrl+1…6` per le sezioni, `Ctrl+P` per lo schermo.
- Tema, movimento ridotto e contrasto elevato seguono Windows.
- Dettagli tecnici solo in Impostazioni.
