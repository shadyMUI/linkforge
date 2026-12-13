# Studio 2: il design di Apple

Data: 13 dicembre 2026. Scopo: capire quali principi Apple rendono un'app chiara e moderna, e quali hanno senso in un'app Windows.

**Metodo.** Ho letto il testo originale delle *Human Interface Guidelines* (accessibilità, barre laterali, tipografia, materiali, layout, movimento, testi, pulsanti, caricamento, modalità scura, introduzione), la guida *Adopting Liquid Glass* e la guida Apple a Duplicazione iPhone, il corrispettivo di Phone Link.

## In breve

1. L'aspetto Apple nasce soprattutto da **gerarchia, spazio e testi semplici**. Il vetro traslucido viene dopo.
2. Apple chiede di usare il vetro **solo su navigazione e controlli, mai sul contenuto**, e con parsimonia [1] [2].
3. L'accessibilità ha numeri precisi: contrasto 4,5:1, testo ingrandibile al 200 %, controlli grandi e distanziati [3].
4. Un'app deve seguire il tema chiaro o scuro del sistema [7]. LinkForge oggi è solo scura.

## I principi, con i numeri

### Gerarchia e layout
- Le cose importanti stanno in alto e dal lato in cui inizia la lettura. Gli elementi collegati si raggruppano con spazio, forme o linee [4].
- **Rivelazione progressiva**: non mostrare tutto insieme [4].
- Uno o due pulsanti in evidenza per schermata, perché di più aumentano lo sforzo di scelta [5].

### Barra laterale
- Icone familiari accanto ai nomi, etichette brevi, al massimo due livelli [6].
- Contenuto e navigazione vanno chiaramente separati [2].

### Materiali
- Il *Liquid Glass* forma uno strato per barre e controlli sopra il contenuto [1].
- La variante "regular" sfoca lo sfondo per mantenere leggibile il testo ed è quella adatta a barre laterali e avvisi [1].
- Trasparenza e movimento devono ridursi quando la persona lo chiede nelle impostazioni [2].

### Testo

| Regola | Valore |
|---|---|
| Dimensione predefinita su Mac | 13 pt, minimo 10 pt [3] |
| Contrasto fino a 17 pt | 4,5:1 [3] |
| Contrasto da 18 pt o in grassetto | 3:1 [3] |
| Ingrandimento del testo | almeno 200 % [3] |
| Pesi | evitare quelli sottili [8] |

Con il nuovo design i titoli di sezione **non sono più tutti in maiuscolo** [2]. LinkForge li usa ovunque, a 11 px.

### Controlli
- Su Mac 28×28 pt come misura normale e 20×20 come minimo; su iPhone 44×44. Circa 12 pt di spazio attorno ai pulsanti con bordo [3].
- Ogni icona deve avere un'etichetta per i lettori schermo [2].
- Mai comunicare qualcosa **solo con il colore** [3].
- Ogni gesto deve avere un'alternativa visibile a schermo [3].

### Parole
- Parole semplici, niente gergo, un verbo sui pulsanti, stessi termini ovunque [9].
- L'introduzione deve essere breve, e i suggerimenti apparire dove servono [10].
- Durante il caricamento mostrare subito qualcosa, per esempio dei segnaposto [11].

### Movimento
- Breve, utile e facoltativo. Nessuna animazione vistosa sulle azioni frequenti [12].

## Duplicazione iPhone: il riferimento per lo specchio

Da copiare [13]:
- Cornice quasi invisibile: la barra del titolo appare portando il puntatore in alto.
- Pulsanti visibili per Home e app recenti, con scorciatoie da tastiera.
- Dimensioni pronte (dimensione iPhone, reale, ingrandisci, riduci), ricordate dall'app.
- File trascinabili in entrambe le direzioni.
- Notifiche sul computer contrassegnate come provenienti dal telefono.

Limiti da conoscere [13]: niente fotocamera né microfono, un solo iPhone per volta, **non disponibile nell'Unione Europea**. LinkForge può quindi offrire in Italia, su Android, un'esperienza che Apple qui non dà.

## Cosa adottare su Windows

| Idea Apple | Scelta per LinkForge |
|---|---|
| Barra laterale in vetro | Sì, con sfocatura leggera e sfondo pieno se la trasparenza è ridotta |
| Angoli ampi e concentrici | Sì: 16 px schede, 10 px controlli. Più morbidi degli 8 e 4 px di Windows |
| Carattere San Francisco | No. Resta Segoe UI Variable, nativo su Windows |
| Controlli da 28 pt | Più grandi: 36-44 px, perché molti PC Windows hanno lo schermo touch |
| Tema del sistema | Sì, chiaro e scuro automatici |
| Vetro sul contenuto | No, Apple stessa lo sconsiglia |
| Marchi e icone Apple o Microsoft | No: icone proprie. "Assomigliare" riguarda struttura e chiarezza |

## Fonti

1. [HIG, Materials](https://developer.apple.com/design/human-interface-guidelines/materials)
2. [Adopting Liquid Glass](https://developer.apple.com/documentation/technologyoverviews/adopting-liquid-glass)
3. [HIG, Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility)
4. [HIG, Layout](https://developer.apple.com/design/human-interface-guidelines/layout)
5. [HIG, Buttons](https://developer.apple.com/design/human-interface-guidelines/buttons)
6. [HIG, Sidebars](https://developer.apple.com/design/human-interface-guidelines/sidebars)
7. [HIG, Dark Mode](https://developer.apple.com/design/human-interface-guidelines/dark-mode)
8. [HIG, Typography](https://developer.apple.com/design/human-interface-guidelines/typography)
9. [HIG, Writing](https://developer.apple.com/design/human-interface-guidelines/writing)
10. [HIG, Onboarding](https://developer.apple.com/design/human-interface-guidelines/onboarding)
11. [HIG, Loading](https://developer.apple.com/design/human-interface-guidelines/loading)
12. [HIG, Motion](https://developer.apple.com/design/human-interface-guidelines/motion)
13. [Apple, controllare iPhone dal Mac](https://support.apple.com/guide/mac-help/mchl444d53a6)
