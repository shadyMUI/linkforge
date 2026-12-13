# Studio 1: Microsoft Phone Link

Data: 13 dicembre 2026. Scopo: capire cosa fa, come è organizzata e dove è debole l'app a cui LinkForge vuole assomigliare.

**Metodo.** Ho letto il testo completo di 16 articoli dell'assistenza Microsoft, le linee guida di design di Windows 11, la pagina del Microsoft Store e alcuni articoli di stampa. I numeri tra parentesi quadre rimandano alle fonti in fondo. Non ho provato l'app dal vivo: ciò che riguarda la sensazione d'uso è segnato come deduzione.

## In breve

1. Il telefono resta sempre visibile a sinistra, con le notifiche. A destra c'è **una sola attività per volta**: Messaggi, Foto, App o Chiamate.
2. Le funzioni migliori dipendono dalla marca del telefono. Lo specchio dello schermo richiede un modello con "Collegamento a Windows" compatibile. Tra gli Xiaomi la pagina ufficiale elenca solo la serie 14T [2]. **Il telefono usato per LinkForge (M2101K7BNY) non compare nell'elenco.**
3. Servono un account Microsoft e lo stesso Wi-Fi [1]. LinkForge non chiede account: è il suo vantaggio principale e va conservato.
4. Microsoft documenta scorciatoie, lettore schermo e lente di ingrandimento. LinkForge non ha nulla di equivalente.

## Come è organizzata

| Zona | Contenuto | Fonte |
|---|---|---|
| Colonna sinistra | Telefono, stato, comandi rapidi, lettore audio, notifiche sempre visibili | [3] [4] [12] |
| Schede principali | Messaggi, Chiamate, App, Foto (su iPhone: Messaggi e Chiamate) | [3] |
| Finestre separate | Schermo del telefono, singole app, chiamata in corso | [5] [6] [8] |
| Fuori dall'app | Menu Start, area notifiche, Esplora file, pannello Condividi | [6] [9] [10] [11] |

Nel 2022 Microsoft ha spostato le notifiche da un pulsante a una colonna sempre visibile e ha introdotto le schede [12]. La stessa Microsoft motiva il cambiamento con la volontà di far sembrare l'app nativa di Windows 11 e di rendere più raggiungibili i contenuti importanti [13].

## Cosa fa, funzione per funzione

### Schermo del telefono e app
- Clic come tocco, clic destro per tornare indietro, clic prolungato per il menu contestuale, trascinamento per selezionare il testo, rotella per scorrere [5].
- **Lo schermo fisico può diventare nero** durante l'uso, per privacy e batteria. Si disattiva con il pulsante di accensione o uno swipe [5].
- Le app si aprono in finestre separate e si possono fissare a Start e alla barra delle applicazioni. Più app insieme richiedono Android 11 [6].
- La lingua della tastiera segue le impostazioni del telefono, non quelle del PC. È un limite dichiarato [5].

### Notifiche
- Ignorarne una sul PC la toglie anche dal telefono, e viceversa [7].
- Risposta diretta, "Cancella tutto", fissa in alto, silenzia per un periodo, filtro per singola app [7].

### Messaggi
- SMS e MMS, nuova conversazione cercando un contatto, emoji, GIF e immagini. Mostra gli ultimi 30 giorni e non permette di eliminarli [14].
- RCS solo su alcuni Samsung [2].

### Chiamate
- Si chiama e si risponde dal PC. **L'audio passa dal Bluetooth**, che è obbligatorio [8].
- Cronologia di 90 giorni, ricerca contatti, tastierino durante la chiamata, muto [8].

### Foto e file
- Foto: trascina sul desktop, Salva con nome, copia, condividi, elimina con conferma [15].
- File: condivisione dal menu di Windows, avanzamento visibile, cartelle di arrivo fisse. Il telefono può comparire in Esplora file; gli eliminati restano 30 giorni in un cestino [10] [16].
- Appunti condivisi di testo e immagini, con un interruttore per disattivarli [16].

### Comandi e stato
- Batteria e connessione, Non disturbare, modalità suoneria, lettore audio con precedente/pausa/successivo. L'audio resta sul telefono [3] [4] [9].
- Hotspot immediato su marche selezionate [17]; fotocamera del telefono come webcam su Windows 11 [18].

## Accessibilità in Phone Link

- **Scorciatoie**: `Ctrl+1…4` per le schede, `Ctrl+P` schermo, `Ctrl+R`/`F5` aggiorna, `Ctrl+Shift+D` Non disturbare, `Ctrl+N` nuovo messaggio, `Ctrl+.` elenco scorciatoie [3].
- **Lettore schermo**: con il servizio attivo, l'Assistente vocale legge il contenuto dello schermo Android e si naviga con `Alt`+frecce [19].
- **Regole tipografiche di Windows 11**: minimo 12 px normale o 14 px semigrassetto, maiuscole solo a inizio frase, 50-60 lettere per riga, allineamento a sinistra [20].
- **Forme**: 8 px per finestre e menu, 4 px per i controlli [21].

## Punti deboli, quindi occasioni per LinkForge

| Limite di Phone Link | Cosa può fare LinkForge |
|---|---|
| Schermo e app solo su modelli selezionati [2] | Funzionare su qualsiasi Android supportato dall'app |
| Account Microsoft obbligatorio [1] | Nessun account, collegamento diretto cifrato |
| Alcune funzioni sparse tra app e Impostazioni di Windows [10] [18] | Un'unica pagina Impostazioni |
| Messaggi solo degli ultimi 30 giorni [14] | Nessun limite di tempo imposto |

## Dove sta andando Microsoft

Queste sono **indiscrezioni**, non prodotti confermati: pannello rapido del telefono nella barra delle applicazioni, app Messaggi separata, cronologia appunti sincronizzata [22]. Indicano una direzione utile: *raggiungere il telefono senza aprire l'app*.

## Fonti

1. [Phone Link, pagina principale](https://support.microsoft.com/en-US/phone-link)
2. [Dispositivi supportati](https://support.microsoft.com/en-US/Windows/Apps/PhoneLink/supported-devices-for-phone-link-experiences)
3. [Scorciatoie da tastiera](https://support.microsoft.com/en-us/windows/apps/phonelink/keyboard-shortcuts-for-phone-link)
4. [Funzioni e impostazioni aggiuntive](https://support.microsoft.com/en-us/windows/apps/phonelink/additional-features-and-settings-in-phone-link)
5. [Schermo del telefono](https://support.microsoft.com/en-us/windows/apps/phonelink/setting-up-and-using-phone-screen-in-the-phone-link)
6. [Usare le app Android sul PC](https://support.microsoft.com/en-us/windows/apps/mobileapps/use-apps-from-your-android-device-on-your-pc)
7. [Notifiche](https://support.microsoft.com/en-us/windows/apps/view-and-manage-mobile-notifications-on-your-pc)
8. [Chiamate](https://support.microsoft.com/en-us/windows/apps/make-and-receive-phone-calls-from-your-pc)
9. [Telefono nel menu Start](https://support.microsoft.com/en-us/windows/apps/phonelink/mobile-device-in-start-menu)
10. [Telefono in Esplora file](https://support.microsoft.com/en-us/windows/experience/fileexplorer/setting-up-and-using-your-phone-in-file-explorer)
11. [Phone Link su Microsoft Store](https://apps.microsoft.com/detail/9nmpj99vjbwv)
12. [9to5Google, redesign del 2022](https://9to5google.com/2022/03/31/windows-11-phone-link-android-redesign/)
13. [Windows Experience Blog, marzo 2022](https://blogs.windows.com/windowsexperience/2022/03/31/evolving-the-connection-between-your-phone-and-your-windows-pc/)
14. [Messaggi](https://support.microsoft.com/en-us/windows/apps/phonelink/send-and-receive-text-messages-from-your-pc)
15. [Foto](https://support.microsoft.com/en-us/windows/apps/photos/view-and-manage-photos-from-your-android-device-on-your-pc)
16. [Trasferire contenuti](https://support.microsoft.com/en-us/windows/apps/phonelink/seamlessly-transfer-content-between-your-devices)
17. [Hotspot immediato](https://support.microsoft.com/en-us/windows/experience/connectivity-networking/instant-hotspot)
18. [Fotocamera come webcam](https://support.microsoft.com/en-us/windows/apps/phonelink/use-your-mobile-device-s-camera)
19. [Accessibilità di app e schermo](https://support.microsoft.com/en-us/windows/apps/phonelink/accessibility-for-apps-and-phone-screen-in-phone-link)
20. [Windows 11, tipografia](https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/typography)
21. [Windows 11, geometria](https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/geometry)
22. [Pureinfotech, novità in prova](https://pureinfotech.com/windows-11-new-phone-link-integration-features/)
