# The English, i18n/en/prev.ftl, says what each message is for. What is missing here shows in English.

## Language

language-name = Italiano

## Common

common-cancel = Annulla
common-close = Chiudi
common-save = Salva

## Settings

settings-title = Impostazioni
settings-appearance = Aspetto
settings-colors = Colori
settings-windows = Finestre
settings-default-app = App predefinita
settings-default-app-label = Apri i file con Cove
settings-default-app-note = Windows permette di scegliere le app predefinite solo nelle sue Impostazioni. Questo apre lì la pagina di Cove.
settings-default-app-status = { $set } tipi di file su { $total } si aprono con Cove.
settings-default-app-button = Imposta come predefinita
settings-default-app-failed = Impossibile impostare Cove come predefinita: { $error }
settings-storage = Archiviazione
settings-version = Cove { $version } ({ $build })

## Markup toolbar

markup-tool-select = Seleziona
markup-tool-area = Selezione rettangolare
markup-tool-highlight = Evidenzia
markup-tool-note = Nota
markup-tool-sign = Firma
markup-tool-redact = Oscura
markup-apply-redactions = Applica oscuramenti
markup-shape-style = Stile forma
markup-border-color = Colore bordo
markup-fill-color = Colore riempimento
markup-text-style = Stile testo
markup-text-bold = Grassetto
markup-text-italic = Corsivo
markup-text-box-color = Colore del riquadro
markup-delete = Elimina
markup-undo = Annulla
markup-redo = Ripeti

## Markup menus

markup-shape-rectangle = Rettangolo
markup-shape-rounded-rectangle = Rettangolo arrotondato
markup-shape-oval = Ovale
markup-shape-line = Linea
markup-shape-arrow = Freccia
markup-shape-star = Stella
markup-shape-polygon = Poligono
markup-shape-speech-bubble = Fumetto
markup-shape-loupe = Lente
markup-shape-mask = Maschera
markup-style-highlight = Evidenziazione
markup-style-underline = Sottolineatura
markup-style-strikethrough = Barrato
markup-style-squiggly = Ondulato
markup-menu-color = Colore
markup-menu-font = Font
markup-menu-size = Dimensione
markup-menu-alignment = Allineamento
markup-line-width = { $width } pt
markup-dashed = Tratteggiata

## Notes

markup-kind-note = Nota
markup-kind-text-box = Casella di testo
markup-kind-stamp = Timbro
markup-kind-redaction = Oscuramento
markup-kind-shape = Forma
markup-note-done = Fine
markup-note-placeholder = Scrivi una nota
markup-notes-empty = Nessuna evidenziazione o nota
markup-notes-empty-hint = Evidenziazioni, note e caselle di testo compaiono qui.
markup-notes-page = Pagina { $page }

## Markup errors

markup-change-failed = Impossibile modificare il documento: { $error }
markup-copy-area-failed = Impossibile copiare l'area: { $error }
markup-document-closed = il documento è stato chiuso
markup-render-area-failed = impossibile elaborare l'area
markup-copy-stopped = la copia si è interrotta

## Signatures

signature-menu-empty = Ancora nessuna firma.
signature-delete = Elimina firma
signature-create = Crea firma…
signature-dialog-title = Crea firma
signature-tab-draw = Disegna
signature-tab-type = Scrivi
signature-tab-image = Immagine
signature-draw-hint = Firma sulla linea con il mouse, la penna o il trackpad.
signature-your-name = Il tuo nome
signature-image-hint = Scegli una foto o una scansione della tua firma su carta bianca.
signature-choose-image = Scegli immagine…
signature-description = Descrizione, ad esempio Nome completo o Iniziali
signature-clear = Cancella
signature-ink = Inchiostro
signature-thickness = Spessore
signature-sign-first = Prima firma, poi salva.
signature-default-name = Firma { $number }
signature-change-failed = Impossibile modificare le firme: { $error }
signature-removing-stopped = la rimozione si è interrotta
signature-saving-stopped = il salvataggio si è interrotto
signature-reading-stopped = la lettura si è interrotta
signature-not-an-image = quel file non è un'immagine che Cove può leggere
signature-no-frames = l'immagine non ha fotogrammi
signature-not-found = nessuna firma trovata nell'immagine

## Dragging

drag-pages-need-document = Le pagine si possono rilasciare su un documento.
drag-image-unsupported = Cove non può aprire questa immagine.
drag-area-failed = Impossibile trascinare l'area: { $error }
drag-pages-failed = Impossibile trascinare le pagine: { $error }
drag-start-failed = Impossibile iniziare il trascinamento.
drag-file-pages = Pagine
drag-file-one-page = { $name } (pagina { $page })
drag-file-page-range = { $name } (pagine { $first }–{ $last })
drag-file-image = Immagine

## PDF window

pdf-opening = Apertura…
pdf-open-failed = Cove non può aprire questo documento
pdf-no-pages = Il documento non ha pagine.
pdf-document-closed = il documento è stato chiuso
pdf-keep-original-failed = impossibile conservare la versione originale: { $error }
pdf-save-failed = Impossibile salvare: { $error }
pdf-nothing-to-paste = Non c'è niente da incollare.
pdf-pasting-stopped = l'operazione Incolla si è interrotta
pdf-file-dialog-failed = Impossibile mostrare la finestra dei file: { $error }
pdf-bookmarks-save-failed = Impossibile salvare i segnalibri: { $error }
pdf-bookmark-page = Pagina { $page }
pdf-password-protected = “{ $name }” è protetto da password
pdf-password = Password
pdf-password-wrong = Password errata. Riprova.
pdf-unlock = Sblocca
pdf-sidebar = Barra laterale
pdf-page-of = di { $count }
pdf-fit-page = Adatta alla pagina
pdf-fit-width = Adatta alla larghezza
pdf-view-two-pages = Due pagine
pdf-undo = Annulla
pdf-redo = Ripeti
pdf-rotate-left = Ruota a sinistra
pdf-rotate-right = Ruota a destra
pdf-inspector = Inspector
pdf-markup = Markup
pdf-search = Cerca
pdf-searching = Ricerca…
pdf-search-match = { $current } di { $total }
pdf-search-match-more = { $current } di { $total }+
pdf-inspector-file = File
pdf-inspector-document = Documento
pdf-inspector-pages = Pagine
pdf-inspector-title = Titolo
pdf-inspector-author = Autore
pdf-inspector-subject = Oggetto
pdf-inspector-keywords = Parole chiave
pdf-inspector-created = Creazione
pdf-inspector-modified = Modifica
pdf-inspector-application = Applicazione
pdf-inspector-producer = Produttore PDF
pdf-inspector-version = Versione
pdf-inspector-security = Sicurezza
pdf-inspector-not-encrypted = Non codificato
pdf-inspector-encrypted = Codificato ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } pagina
   *[other] { $count } pagine
}
pdf-inspector-page-size = Dimensioni pagina
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } in)
pdf-loading = Caricamento…
pdf-tab-pages = Pagine
pdf-tab-contents = Indice
pdf-tab-notes = Evidenziazioni e note
pdf-tab-bookmarks = Segnalibri
pdf-no-outline = Nessun indice
pdf-no-outline-detail = Questo documento non ha un indice.
pdf-no-bookmarks = Nessun segnalibro
pdf-no-bookmarks-detail = Premi { $keys } per aggiungere un segnalibro a una pagina.
pdf-no-bookmarks-detail-unbound = Le pagine con segnalibro compaiono qui.
pdf-remove-bookmark = Rimuovi segnalibro

## Page editing

pages-insert-blank = Inserisci pagina vuota
pages-insert-file = Inserisci da file…
pages-copy = { $count ->
    [one] Copia pagina
   *[other] Copia pagine
}
pages-paste = { $count ->
    [one] Incolla pagina
   *[other] Incolla { $count } pagine
}
pages-crop = Ritaglia alla selezione
pages-select-all = Seleziona tutte le pagine
pages-delete = { $count ->
    [one] Elimina pagina
   *[other] Elimina pagine
}
pages-apply-redactions = Applica oscuramenti…
pages-no-copied = Non ci sono pagine copiate da incollare.
pages-copied = { $count ->
    [one] { $count } pagina copiata.
   *[other] { $count } pagine copiate.
}
pages-copy-failed = Impossibile copiare le pagine: { $error }
pages-reading-stopped = la lettura si è interrotta
pages-read-failed = Impossibile leggere il file: { $error }
pages-at-least-one = Un documento deve avere almeno una pagina.
pages-crop-needs-area = Prima scegli un'area con lo strumento di selezione rettangolare.
pages-change-failed = Impossibile modificare le pagine: { $error }
pages-no-redactions = Non c'erano oscuramenti da applicare.
pages-redactions-applied = { $count ->
    [one] { $count } oscuramento applicato.
   *[other] { $count } oscuramenti applicati.
}
pages-forget-versions-failed = Impossibile eliminare le versioni precedenti: { $error }
pages-redact-title = Applicare gli oscuramenti?
pages-redact-body = { $count ->
    [one] Testo, immagini e disegni sotto il segno vengono rimossi definitivamente dal documento, e il segno diventa un riquadro nero. L'operazione non si può annullare, e le versioni precedenti di questo file conservate da Cove vengono eliminate.
   *[other] Testo, immagini e disegni sotto i { $count } segni vengono rimossi definitivamente dal documento, e i segni diventano riquadri neri. L'operazione non si può annullare, e le versioni precedenti di questo file conservate da Cove vengono eliminate.
}
pages-redact-apply = Applica

## PDF export

pages-export-title = Esporta
pages-export-format = Formato
pages-export-reduce = Riduci dimensioni file (immagini a 150 dpi)
pages-export-flatten = Appiattisci annotazioni e campi dei moduli
pages-export-flatten-detail = Il markup e i campi compilati diventano parte delle pagine e non si possono più modificare. I segni di oscuramento non ancora applicati vengono esclusi.
pages-export-encrypt = Codifica con una password
pages-export-password = Password
pages-export-verify-password = Verifica password
pages-export-resolution = Risoluzione
pages-export-dpi = { $dpi } dpi
pages-export-quality = Qualità
pages-export-quality-low = Bassa
pages-export-quality-medium = Media
pages-export-quality-high = Alta
pages-export-quality-best = Massima
pages-export-one-file = Tutte le pagine vanno in un unico file.
pages-export-file-per-page = Ogni pagina viene salvata in un file a sé, numerato a partire dal nome che scegli.
pages-export-selected-only = { $count ->
    [one] Solo la pagina selezionata
   *[other] Solo le { $count } pagine selezionate
}
pages-export-choose = Esporta…
pages-export-no-password = Inserisci una password.
pages-export-password-mismatch = Le password non corrispondono.
pages-export-file-name = { $name } (esportato)
pages-export-untitled = documento
pages-export-same-file = Esporta in un nuovo file; questo documento si salva da solo.
pages-export-exporting = Esportazione di “{ $name }”…
pages-export-done = “{ $name }” esportato.
pages-export-done-images = { $count } immagini esportate.
pages-export-failed = Impossibile esportare: { $error }
pages-export-stopped = l'esportazione si è interrotta

## Start window

app-start-open = Apri…
app-viewer-missing = { $kind }: questo visore non è ancora pronto.
app-cannot-open = Cove non può aprire questo tipo di file.
app-cannot-read = Cove non può leggere questo file: { $error }
app-kind-pdf = Documento PDF
app-kind-image = Immagine { $format }
app-kind-svg = Disegno SVG
app-kind-markdown = Documento Markdown
app-file-dialog-failed = Impossibile mostrare la finestra dei file: { $error }

## Actions

action-open = Apri
action-settings = Impostazioni

## Toolbar

app-toolbar-more = Altro

## File facts

app-fact-name = Nome
app-fact-folder = Cartella
app-fact-size = Dimensioni
app-fact-modified = Modifica
app-size-bytes = { $count } byte
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-open-failed = Impossibile aprire { $uri }: { $error }
app-copy-no-pixels = l'area non ha pixel
app-clipboard-open-failed = Impossibile aprire gli appunti: { $error }

## Printing

print-failed = Impossibile stampare: { $error }
print-stopped = La stampa si è interrotta
print-no-window = Impossibile stampare: nessuna finestra su cui mostrare la finestra di stampa
print-dialog-failed = Impossibile mostrare la finestra di stampa: { $error }
print-job-not-started = la stampante non ha avviato il lavoro
print-printer-stopped = la stampante si è fermata

## File dialogs

dialog-open = Apri
dialog-filter-all = Tutti i file supportati
dialog-filter-pdf = Documenti PDF
dialog-filter-images = Immagini
dialog-filter-svg = Disegni SVG
dialog-filter-markdown = Markdown
dialog-choose-signatures = Scegli la cartella delle firme
dialog-choose-versions = Scegli la cartella della cronologia versioni

## Settings, continued

settings-language = Lingua
settings-language-system = Predefinita di sistema: { $language }
settings-input-language = Lingua di immissione
settings-input-language-system = Segui il layout della tastiera
settings-input-language-note = Imposta il lato da cui parte un campo di testo vuoto. Il testo che scrivi mantiene la propria direzione.
settings-appearance-system = Sistema
settings-appearance-light = Chiaro
settings-appearance-dark = Scuro
settings-system-accent-note = I colori derivano dal colore principale del sistema.
settings-accent-chosen-note = I colori derivano dal colore scelto qui sotto.
settings-animations = Animazioni
settings-animations-note = Barre, pannelli e pagine che scorrono, menu e finestre che appaiono in dissolvenza.
settings-animations-reduced = Disattivate finché il sistema richiede di ridurre il movimento.
settings-recent-previews = Mostra anteprime dei file recenti
settings-recent-previews-note = Una piccola immagine di ogni PDF o immagine recente nella finestra iniziale. Disattivato, le righe mostrano il riquadro del loro tipo e nessun file recente viene letto.
settings-storage-signatures = Cartella delle firme
settings-storage-versions = Cartella della cronologia versioni
settings-storage-bookmarks = File dei segnalibri
settings-storage-apply = Applica
settings-storage-choose = Scegli…
settings-storage-note = I file già conservati in una posizione precedente restano lì; spostali per continuare a usarli. Le impostazioni di Cove vengono salvate in { $file }.
settings-save-failed = Impossibile salvare le impostazioni: { $error }
settings-full-path = Usa un percorso completo, ad esempio C:\Cove.
settings-path-is-folder = { $path } è una cartella, non un file.
settings-folder-missing = La cartella { $path } non esiste. Creala prima, oppure scegline una.
settings-path-is-file = { $path } è un file, non una cartella.
settings-cannot-write = Cove non può scrivere in { $path }: { $error }.

## Export dialog

export-title = Esporta
export-format = Formato
export-quality = Qualità
export-size = Dimensioni
export-choose = Esporta…
export-menu-export = Esporta…
export-menu-print = Stampa…
export-format-webp = WebP (senza perdita)
export-format-unknown = immagine
export-quality-low = Bassa
export-quality-medium = Media
export-quality-high = Alta
export-quality-best = Massima
export-size-actual = Dimensioni reali
export-size-scale = { $scale }×
export-size-pixels = { $width } × { $height } pixel
export-dialog-failed = Impossibile mostrare la finestra di salvataggio: { $error }
export-done = Esportato in { $path }
export-failed = Impossibile esportare: { $error }
export-stopped = l'esportazione si è interrotta

## Image window

image-marked-no-edit = Le immagini con markup non si possono modificare. Esporta per conservare il markup, oppure eliminalo e chiudi la barra Markup.
image-loading-stopped = il caricamento si è interrotto
image-reverting-stopped = il ripristino si è interrotto
image-rendering-stopped = l'elaborazione si è interrotta
image-saving-stopped = il salvataggio si è interrotto
image-markup-stopped = il markup si è interrotto
image-no-version-store = Nessuna posizione in cui conservare le versioni
image-revert-failed = Impossibile ripristinare: { $error }
image-read-failed = Impossibile leggere { $path }: { $error }
image-keep-original-failed = Impossibile conservare la versione originale: { $error }
image-save-failed = Impossibile salvare { $path }: { $error }
image-markup-start-failed = Impossibile avviare il markup: { $error }
image-cannot-edit = Le animazioni e i disegni SVG non si possono modificare.
image-mark-up-wait = Attendi la fine della modifica, poi annota.
image-crop-needs-selection = Prima trascina una selezione (strumento Seleziona), poi ritaglia.
image-size-needed = Inserisci larghezza e altezza in pixel.
image-cannot-save-format = Le modifiche a “{ $name }” non si possono salvare nel suo formato. Usa Esporta ({ $keys }).
image-cannot-save-format-unbound = Le modifiche a “{ $name }” non si possono salvare nel suo formato. Usa Esporta.
image-cannot-export-animation = Le animazioni non si possono ancora esportare.
image-drop-pages = Le pagine si possono rilasciare su un documento.
image-drag-failed = Impossibile iniziare il trascinamento.
image-picture-save-failed = Impossibile salvare l'immagine nella cartella Download.
image-open-failed = Cove non può aprire questa immagine
image-opening = Apertura…
image-name-mismatch-title = Il nome non corrisponde al formato
image-name-mismatch = “{ $name }” verrà salvato come file { $format }, ma il suo nome termina con .{ $extension }. Altre app potrebbero non aprirlo.
image-name-mismatch-no-extension = “{ $name }” verrà salvato come file { $format }, ma il suo nome non ha estensione. Altre app potrebbero non aprirlo.
image-choose-again = Scegli di nuovo
image-save-as-is = Salva così
image-dimensions = { $width } × { $height }
image-frame-position = fotogramma { $current } di { $total }
image-position = { $current } di { $total }
image-fit = Adatta alla finestra
image-undo = Annulla
image-redo = Ripeti
image-inspector = Inspector
image-adjust-color = Regola colore
image-adjust-size = Regola dimensioni
image-exposure = Esposizione
image-contrast = Contrasto
image-saturation = Saturazione
image-temperature = Temperatura
image-tint = Tinta
image-sepia = Seppia
image-sharpness = Nitidezza
image-levels = Livelli
image-black-point = Punto del nero
image-midtones = Mezzitoni
image-white-point = Punto del bianco
image-reset-all = Ripristina tutto
image-current-size = Dimensioni attuali: { $width } × { $height } pixel
image-width = Larghezza
image-height = Altezza
image-scale-proportionally = Ridimensiona in proporzione
image-resize = Ridimensiona
image-inspector-loading = Caricamento…
image-file = File
image-format = Formato
image-dimensions-label = Dimensioni
image-pixels = { $width } × { $height } pixel
image-no-camera = Nessuna informazione sulla fotocamera.
image-location = Posizione
image-remove-location = Rimuovi informazioni sulla posizione
image-no-location = Nessuna informazione sulla posizione.
image-keywords-description = Parole chiave e descrizione
image-keywords-hint = Parole chiave, separate da virgole
image-description = Descrizione
image-keywords-unsupported = Le parole chiave si possono salvare nei file JPEG, PNG e WebP.
image-revert-to = Ripristina a
image-no-versions = Nessuna versione precedente.
image-revert = Ripristina
image-close-title = Chiudere senza esportare il markup?
image-close-body = { $count ->
    [one] Il markup su un'immagine dura solo finché la sua finestra è aperta. Esporta l'immagine per conservarlo: il markup viene disegnato nella copia che salvi.
   *[other] Il markup sulle immagini dura solo finché la loro finestra è aperta. Esporta ogni immagine per conservarlo: il markup viene disegnato nella copia che salvi.
}
image-close-anyway = Chiudi comunque

## Markdown

markdown-reading-stopped = la lettura si è interrotta
markdown-read-failed = Cove non può leggere questo file
markdown-draw-failed = Impossibile disegnare il documento
markdown-export-size = L'intero documento, { $width } × { $height } pixel
markdown-match = { $current } di { $total }
markdown-search = Cerca
markdown-inspector = Inspector
markdown-file = File
markdown-document = Documento
markdown-words = Parole
markdown-lines = Righe
markdown-pictures = Immagini

## Image details

image-meta-camera = Fotocamera
image-meta-exposure = Esposizione
image-meta-image = Immagine
image-meta-make = Marca
image-meta-model = Modello
image-meta-lens = Obiettivo
image-meta-exposure-time = Tempo di esposizione
image-meta-f-number = Numero f
image-meta-iso = ISO
image-meta-focal-length = Lunghezza focale
image-meta-exposure-bias = Compensazione dell'esposizione
image-meta-flash = Flash
image-meta-date-taken = Data dello scatto
image-meta-orientation = Orientamento
image-meta-color-space = Spazio colore
image-meta-software = Software
image-meta-artist = Artista
image-meta-copyright = Copyright
image-meta-seconds = { $value } s
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
image-meta-orientation-value = { $value ->
    [1] Normale
    [2] Riflessa orizzontalmente
    [3] Ruotata di 180°
    [4] Riflessa verticalmente
    [5] Riflessa orizzontalmente, ruotata di 90° in senso antiorario
    [6] Ruotata di 90° in senso orario
    [7] Riflessa orizzontalmente, ruotata di 90° in senso orario
    [8] Ruotata di 90° in senso antiorario
   *[other] Sconosciuta ({ $value })
}
image-meta-flash-value = { $fired ->
    [yes] Scattato
   *[no] Non scattato
}{ $mode ->
    [on] , forzato
    [off] , disattivato
    [auto] , automatico
   *[unknown] {""}
}{ $redeye ->
    [yes] , riduzione occhi rossi
   *[no] {""}
}
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Non calibrato
   *[other] Altro ({ $code })
}

## Errors

error-pdf-open = impossibile aprire il documento: { $detail }
error-pdf-page-out-of-range = la pagina { $page } non esiste
error-pdf-password-protected = il documento è protetto da password; aprilo e copiane invece le pagine
error-pdf-no-pages = nessuna pagina da estrarre
error-pdf-crop-outside = l'area di ritaglio è fuori dalla pagina
error-pdf-closed = documento chiuso
error-pdf-saved-unreadable = il documento salvato non si apre più
error-image-read = impossibile leggere il file: { $detail }
error-image-invalid = l'immagine è danneggiata o non valida: { $detail }
error-image-unsupported = le immagini { $format } non sono ancora supportate
error-image-encode = impossibile codificare l'immagine: { $detail }
error-exif-malformed = i dati EXIF non sono validi
error-settings-read = impossibile leggere le impostazioni: { $detail }
error-settings-invalid = impostazioni non valide: { $detail }
error-remove-location = impossibile rimuovere la posizione: { $error }
error-location-unsupported = le informazioni sulla posizione si possono rimuovere dai file JPEG, PNG, WebP e TIFF
error-xmp-unsupported = parole chiave e descrizioni si possono salvare solo nei file JPEG, PNG e WebP

## Formats

format-camera-raw = RAW della fotocamera

## The menu

menu-about = Informazioni su Cove
menu-settings = Impostazioni…
menu-quit = Esci
menu-file = File
menu-open = Apri…
menu-clear-recent = Cancella menu
menu-close = Chiudi finestra
menu-export = Esporta…
menu-share = Condividi
menu-print = Stampa…
menu-edit = Modifica
menu-undo = Annulla
menu-redo = Ripeti
menu-cut = Taglia
menu-copy = Copia
menu-paste = Incolla
menu-select-all = Seleziona tutto
menu-find = Trova
menu-find-next = Trova successivo
menu-find-previous = Trova precedente
menu-view = Visualizza
menu-hide-sidebar = Nascondi barra laterale
menu-thumbnails = Miniature
menu-contents = Indice
menu-notes = Evidenziazioni e note
menu-bookmarks = Segnalibri
menu-zoom-in = Ingrandisci
menu-zoom-out = Riduci
menu-actual-size = Dimensioni reali
menu-zoom-to-fit = Adatta alla finestra
menu-inspector = Mostra Inspector
menu-slideshow = Presentazione
menu-full-screen = Schermo intero
menu-go = Vai
menu-next-page = Pagina successiva
menu-previous-page = Pagina precedente
menu-go-to-page = Vai alla pagina…
menu-bookmark = Aggiungi segnalibro
menu-tools = Strumenti
menu-markup = Mostra barra strumenti Markup
menu-rotate-left = Ruota a sinistra
menu-rotate-right = Ruota a destra
menu-crop = Ritaglia
menu-adjust-color = Regola colore…
menu-window = Finestra
menu-minimize = Riduci a icona
menu-zoom = Ingrandisci

## Outside control

settings-tab-general = Generali
settings-tab-agents = Agenti
settings-allow-outside-control = Consenti il controllo esterno
settings-allow-outside-control-note = Gli agenti IA possono leggere e modificare i tuoi file in Cove tramite Cove --mcp. Cove chiede prima di ogni nuovo agente.
settings-allowed-agents = Consentiti: { $agents }
settings-forget-agents = Dimentica
agent-prompt-title = Consentire a { $agent } di controllare Cove?
agent-prompt-body = { $agent } chiede di usare il controllo esterno di Cove per leggere i tuoi file aperti e modificarli. Puoi disattivare il controllo esterno in Impostazioni.
agent-prompt-allow = Consenti
agent-prompt-deny = Non consentire
settings-ask-before-note = Chiedi prima che un agente:
settings-ask-reading = Legga un file
settings-ask-viewing = Cambi la vista o una finestra
settings-ask-marking-up = Aggiunga markup a un file
agent-ask-read = Consentire a { $agent } di leggere questo file?
agent-ask-view = Consentire a { $agent } di cambiare la vista?
agent-ask-markup = Consentire a { $agent } di aggiungere markup a questo file?
agent-ask-body = { $agent } chiede di usare “{ $tool }”. In Impostazioni scegli su cosa chiede Cove.

## The assistant

settings-tab-assistant = Assistente
settings-assistant-none = Ancora nessun modello. Aggiungine uno qui sotto: un modello locale, come quelli di Ollama, resta su questo computer; un modello cloud richiede una chiave API del suo fornitore.
settings-assistant-in-use = In uso
settings-assistant-use = Usa
settings-assistant-remove = Rimuovi
settings-assistant-add = Aggiungi un modello
settings-assistant-compatible = Server compatibile con OpenAI
settings-assistant-model = Modello, ad esempio { $example }
settings-assistant-key = Chiave API
settings-assistant-address = Indirizzo, ad esempio { $example }
settings-assistant-context = Contesto
settings-assistant-context-size = { $thousands }K token
settings-assistant-context-note = Un contesto più ampio permette all'assistente di leggere una parte maggiore di un file in una chat, ma il modello occupa più memoria e può rispondere più lentamente.
settings-assistant-add-button = Aggiungi
settings-assistant-use-key = Continua
settings-assistant-key-where = Crea una chiave sul sito di { $provider } e incollala qui.
settings-assistant-get-key = Ottieni una chiave API
settings-assistant-key-kept = La tua chiave di { $provider } è conservata nel portachiavi di sistema.
settings-assistant-change-key = Cambia chiave
settings-assistant-key-refused = { $provider } ha rifiutato questa chiave. Controlla che sia stata copiata per intero, dall'account giusto.
settings-assistant-found-at = { $provider } è in esecuzione su { $address }.
settings-assistant-no-server = Cove non ha trovato { $provider } in esecuzione su questo computer. Avvialo, o indica il suo indirizzo qui sotto.
settings-assistant-get-server = Ottieni { $provider }
settings-assistant-look-again = Cerca di nuovo
settings-assistant-other-address = Usa un altro indirizzo
settings-assistant-looking = Ricerca dei modelli…
settings-assistant-found-none = { $provider } non ha ancora modelli. Scaricane uno con { $provider }, poi cerca di nuovo.
settings-assistant-recommended = Consigliato
settings-assistant-uses-tools = Usa strumenti
settings-assistant-sees = Vede le immagini
settings-assistant-no-tools = Non può usare strumenti, che servono all'assistente
settings-assistant-added-tag = Aggiunto
settings-assistant-trying = Prova in corso…
settings-assistant-fix-it = Apri la pagina
settings-assistant-added = { $model } ha risposto ed è stato aggiunto.
settings-assistant-key-needed = Questo modello richiede una chiave API.
settings-assistant-key-failed = Impossibile conservare la chiave nel portachiavi: { $error }
assistant-title = Assistente
assistant-new-chat = Nuova chat
assistant-ask = Chiedi qualcosa su questo file
assistant-send = Invia
assistant-stop = Interrompi
assistant-thinking = Sta pensando…
assistant-thoughts = Ragionamento
assistant-running = In esecuzione…
assistant-stopped = Interrotto.
assistant-compacting = Riassunto della parte precedente della chat
assistant-compacted = La chat stava diventando troppo lunga perché { $model } la legga tutta insieme, quindi la parte precedente è stata riassunta. L'assistente potrebbe rileggere alcune pagine.
assistant-shortened = La chat era troppo lunga perché { $model } la legga tutta insieme, quindi i risultati precedenti degli strumenti sono stati omessi. L'assistente potrebbe rileggere alcune pagine.
assistant-no-model = Prima aggiungi un modello in Impostazioni.
assistant-add-model = L'assistente ha bisogno di un modello: un modello cloud con la sua chiave API, o un modello locale.
assistant-open-settings = Aggiungi un modello
assistant-switched = Ora stai parlando con { $model }.
assistant-add-another = Aggiungi un modello…
assistant-group-local = { $provider } su questo computer
assistant-group-remote = { $provider } su { $host }
assistant-problem-context = La conversazione non rientra più in ciò che { $model } può leggere in una volta. Inizia una nuova chat, o scegli un modello che possa leggere di più.
assistant-problem-key = { $provider } ha rifiutato la chiave API. Controllala in Impostazioni.
assistant-problem-rate = { $provider } chiede di rallentare. Riprova tra un momento.
assistant-problem-rate-said = { $provider } chiede di rallentare: { $message }
assistant-problem-credit = { $provider } dice che l'account non ha credito. Un nuovo account deve acquistarne sul sito di { $provider } prima che la sua chiave funzioni; poi riprova.
assistant-problem-model = { $provider } non ha nessun modello chiamato { $model }. Controlla il nome in Impostazioni.
assistant-problem-unavailable = { $provider } è occupato o ha problemi. Riprova tra un momento.
assistant-problem-unreachable = Cove non è riuscito a raggiungere { $provider }. Controlla la connessione, o che il server sia in esecuzione.
assistant-problem-refused = { $model } si è rifiutato di rispondere.
assistant-problem-other = { $model } non ha risposto: { $message }
pdf-look-up = Cerca «{ $text }» nel dizionario (Google)
pdf-open-link = Apri link
