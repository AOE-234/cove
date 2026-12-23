# The English, i18n/en/prev.ftl, says what each message is for. What is missing here shows in English.

## Language

language-name = Dansk

## Common

common-cancel = Annuller
common-close = Luk
common-save = Gem

## Settings

settings-title = Indstillinger
settings-appearance = Udseende
settings-colors = Farver
settings-windows = Vinduer
settings-default-app = Standardapp
settings-default-app-label = Åbn filer med Cove
settings-default-app-note = Windows lader dig kun vælge standardapps i sine egne Indstillinger. Dette åbner Coves side der.
settings-default-app-status = { $set } af { $total } filtyper åbnes med Cove.
settings-default-app-button = Gør til standard
settings-default-app-failed = Cove kunne ikke gøres til standard: { $error }
settings-storage = Lagring
settings-version = Cove { $version } ({ $build })

## Markup toolbar

markup-tool-select = Vælg
markup-tool-area = Rektangulær markering
markup-tool-highlight = Fremhæv
markup-tool-note = Note
markup-tool-sign = Underskriv
markup-tool-redact = Sværte
markup-apply-redactions = Anvend sværtninger
markup-shape-style = Figurstil
markup-border-color = Kantfarve
markup-fill-color = Fyldfarve
markup-text-style = Tekststil
markup-text-bold = Fed
markup-text-italic = Kursiv
markup-text-box-color = Feltets farve
markup-delete = Slet
markup-undo = Fortryd
markup-redo = Gentag

## Markup menus

markup-shape-rectangle = Rektangel
markup-shape-rounded-rectangle = Afrundet rektangel
markup-shape-oval = Oval
markup-shape-line = Linje
markup-shape-arrow = Pil
markup-shape-star = Stjerne
markup-shape-polygon = Polygon
markup-shape-speech-bubble = Taleboble
markup-shape-loupe = Lup
markup-shape-mask = Maske
markup-style-highlight = Fremhævning
markup-style-underline = Understregning
markup-style-strikethrough = Gennemstregning
markup-style-squiggly = Bølgelinje
markup-menu-color = Farve
markup-menu-font = Skrift
markup-menu-size = Størrelse
markup-menu-alignment = Justering
markup-line-width = { $width } pt
markup-dashed = Stiplet

## Notes

markup-kind-note = Note
markup-kind-text-box = Tekstfelt
markup-kind-stamp = Stempel
markup-kind-redaction = Sværtning
markup-kind-shape = Figur
markup-note-done = Færdig
markup-note-placeholder = Skriv en note
markup-notes-empty = Ingen fremhævninger eller noter
markup-notes-empty-hint = Fremhævninger, noter og tekstfelter vises her.
markup-notes-page = Side { $page }

## Markup errors

markup-change-failed = Dokumentet kunne ikke ændres: { $error }
markup-copy-area-failed = Området kunne ikke kopieres: { $error }
markup-document-closed = dokumentet blev lukket
markup-render-area-failed = området kunne ikke gengives
markup-copy-stopped = kopieringen stoppede

## Signatures

signature-menu-empty = Ingen underskrifter endnu.
signature-delete = Slet underskrift
signature-create = Opret underskrift…
signature-dialog-title = Opret underskrift
signature-tab-draw = Tegn
signature-tab-type = Skriv
signature-tab-image = Billede
signature-draw-hint = Skriv under på linjen med mus, pen eller pegefelt.
signature-your-name = Dit navn
signature-image-hint = Vælg et foto eller en scanning af din underskrift på hvidt papir.
signature-choose-image = Vælg billede…
signature-description = Beskrivelse, f.eks. Fuldt navn eller Initialer
signature-clear = Ryd
signature-ink = Blæk
signature-thickness = Tykkelse
signature-sign-first = Skriv under først, og gem derefter.
signature-default-name = Underskrift { $number }
signature-change-failed = Underskrifterne kunne ikke ændres: { $error }
signature-removing-stopped = fjernelsen stoppede
signature-saving-stopped = lagringen stoppede
signature-reading-stopped = læsningen stoppede
signature-not-an-image = filen er ikke et billede, som Cove kan læse
signature-no-frames = billedet har ingen enkeltbilleder
signature-not-found = der blev ikke fundet nogen underskrift i billedet

## Dragging

drag-pages-need-document = Sider kan slippes på et dokument.
drag-image-unsupported = Cove kan ikke åbne dette billede.
drag-area-failed = Området kunne ikke trækkes: { $error }
drag-pages-failed = Siderne kunne ikke trækkes: { $error }
drag-start-failed = Trækningen kunne ikke startes.
drag-file-pages = Sider
drag-file-one-page = { $name } (side { $page })
drag-file-page-range = { $name } (sider { $first }–{ $last })
drag-file-image = Billede

## PDF window

pdf-opening = Åbner…
pdf-open-failed = Cove kan ikke åbne dette dokument
pdf-no-pages = Dokumentet har ingen sider.
pdf-document-closed = dokumentet blev lukket
pdf-keep-original-failed = den oprindelige version kunne ikke bevares: { $error }
pdf-save-failed = Kunne ikke gemme: { $error }
pdf-nothing-to-paste = Der er intet at indsætte.
pdf-pasting-stopped = indsættelsen stoppede
pdf-file-dialog-failed = Fildialogen kunne ikke vises: { $error }
pdf-bookmarks-save-failed = Bogmærker kunne ikke gemmes: { $error }
pdf-bookmark-page = Side { $page }
pdf-password-protected = “{ $name }” er beskyttet med en adgangskode
pdf-password = Adgangskode
pdf-password-wrong = Forkert adgangskode. Prøv igen.
pdf-unlock = Lås op
pdf-sidebar = Sidepanel
pdf-page-of = af { $count }
pdf-fit-page = Hel side
pdf-fit-width = Sidebredde
pdf-view-two-pages = To sider
pdf-undo = Fortryd
pdf-redo = Gentag
pdf-rotate-left = Roter mod venstre
pdf-rotate-right = Roter mod højre
pdf-inspector = Inspektør
pdf-markup = Markering
pdf-search = Søg
pdf-searching = Søger…
pdf-search-match = { $current } af { $total }
pdf-search-match-more = { $current } af { $total }+
pdf-inspector-file = Fil
pdf-inspector-document = Dokument
pdf-inspector-pages = Sider
pdf-inspector-title = Titel
pdf-inspector-author = Forfatter
pdf-inspector-subject = Emne
pdf-inspector-keywords = Nøgleord
pdf-inspector-created = Oprettet
pdf-inspector-modified = Ændret
pdf-inspector-application = Program
pdf-inspector-producer = PDF-producent
pdf-inspector-version = Version
pdf-inspector-security = Sikkerhed
pdf-inspector-not-encrypted = Ikke krypteret
pdf-inspector-encrypted = Krypteret ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } side
   *[other] { $count } sider
}
pdf-inspector-page-size = Sidestørrelse
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } tommer)
pdf-loading = Indlæser…
pdf-tab-pages = Sider
pdf-tab-contents = Indhold
pdf-tab-notes = Fremhævninger og noter
pdf-tab-bookmarks = Bogmærker
pdf-no-outline = Ingen indholdsfortegnelse
pdf-no-outline-detail = Dette dokument har ingen disposition.
pdf-no-bookmarks = Ingen bogmærker
pdf-no-bookmarks-detail = Tryk på { $keys } for at sætte et bogmærke på en side.
pdf-no-bookmarks-detail-unbound = Sider med bogmærker vises her.
pdf-remove-bookmark = Fjern bogmærke

## Page editing

pages-insert-blank = Indsæt tom side
pages-insert-file = Indsæt fra fil…
pages-copy = { $count ->
    [one] Kopier side
   *[other] Kopier sider
}
pages-paste = { $count ->
    [one] Indsæt side
   *[other] Indsæt { $count } sider
}
pages-crop = Beskær til markering
pages-select-all = Vælg alle sider
pages-delete = { $count ->
    [one] Slet side
   *[other] Slet sider
}
pages-apply-redactions = Anvend sværtninger…
pages-no-copied = Der er ingen kopierede sider at indsætte.
pages-copied = { $count ->
    [one] { $count } side kopieret.
   *[other] { $count } sider kopieret.
}
pages-copy-failed = Siderne kunne ikke kopieres: { $error }
pages-reading-stopped = læsningen stoppede
pages-read-failed = Filen kunne ikke læses: { $error }
pages-at-least-one = Et dokument skal have mindst én side.
pages-crop-needs-area = Vælg først et område med værktøjet til rektangulær markering.
pages-change-failed = Siderne kunne ikke ændres: { $error }
pages-no-redactions = Der var ingen sværtninger at anvende.
pages-redactions-applied = { $count ->
    [one] { $count } sværtning anvendt.
   *[other] { $count } sværtninger anvendt.
}
pages-forget-versions-failed = Tidligere versioner kunne ikke slettes: { $error }
pages-redact-title = Anvend sværtninger?
pages-redact-body = { $count ->
    [one] Tekst, billeder og tegninger under markeringen fjernes permanent fra dokumentet, og markeringen bliver til en sort boks. Det kan ikke fortrydes, og de tidligere versioner af filen, som Cove gemmer, slettes.
   *[other] Tekst, billeder og tegninger under de { $count } markeringer fjernes permanent fra dokumentet, og markeringerne bliver til sorte bokse. Det kan ikke fortrydes, og de tidligere versioner af filen, som Cove gemmer, slettes.
}
pages-redact-apply = Anvend

## PDF export

pages-export-title = Eksporter
pages-export-format = Format
pages-export-reduce = Reducer filstørrelse (billeder i 150 dpi)
pages-export-flatten = Gør annoteringer og formularfelter flade
pages-export-flatten-detail = Markeringer og udfyldte felter bliver en del af siderne og kan ikke længere redigeres. Sværtninger, der ikke er anvendt endnu, udelades.
pages-export-encrypt = Krypter med en adgangskode
pages-export-password = Adgangskode
pages-export-verify-password = Bekræft adgangskode
pages-export-resolution = Opløsning
pages-export-dpi = { $dpi } dpi
pages-export-quality = Kvalitet
pages-export-quality-low = Lav
pages-export-quality-medium = Middel
pages-export-quality-high = Høj
pages-export-quality-best = Bedst
pages-export-one-file = Alle sider samles i én fil.
pages-export-file-per-page = Hver side gemmes som sin egen fil med et nummer efter det navn, du vælger.
pages-export-selected-only = { $count ->
    [one] Kun den valgte side
   *[other] Kun de { $count } valgte sider
}
pages-export-choose = Eksporter…
pages-export-no-password = Angiv en adgangskode.
pages-export-password-mismatch = Adgangskoderne er ikke ens.
pages-export-file-name = { $name } (eksporteret)
pages-export-untitled = dokument
pages-export-same-file = Eksporter til en ny fil; dette dokument gemmes automatisk.
pages-export-exporting = Eksporterer “{ $name }”…
pages-export-done = “{ $name }” er eksporteret.
pages-export-done-images = { $count } billeder er eksporteret.
pages-export-failed = Kunne ikke eksportere: { $error }
pages-export-stopped = eksporten stoppede

## Start window

app-start-open = Åbn…
app-viewer-missing = { $kind }: denne fremviser findes ikke endnu.
app-cannot-open = Cove kan ikke åbne denne filtype.
app-cannot-read = Cove kan ikke læse denne fil: { $error }
app-kind-pdf = PDF-dokument
app-kind-image = { $format }-billede
app-kind-svg = SVG-tegning
app-kind-markdown = Markdown-dokument
app-file-dialog-failed = Fildialogen kunne ikke vises: { $error }

## Actions

action-open = Åbn
action-settings = Indstillinger

## Toolbar

app-toolbar-more = Mere

## File facts

app-fact-name = Navn
app-fact-folder = Mappe
app-fact-size = Størrelse
app-fact-modified = Ændret
app-size-bytes = { $count } byte
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-open-failed = { $uri } kunne ikke åbnes: { $error }
app-copy-no-pixels = området har ingen pixels
app-clipboard-open-failed = Udklipsholderen kunne ikke åbnes: { $error }

## Printing

print-failed = Kunne ikke udskrive: { $error }
print-stopped = Udskrivningen stoppede
print-no-window = Kunne ikke udskrive: intet vindue at vise udskrivningsdialogen over
print-dialog-failed = Udskrivningsdialogen kunne ikke vises: { $error }
print-job-not-started = printeren startede ikke jobbet
print-printer-stopped = printeren stoppede

## File dialogs

dialog-open = Åbn
dialog-filter-all = Alle understøttede filer
dialog-filter-pdf = PDF-dokumenter
dialog-filter-images = Billeder
dialog-filter-svg = SVG-tegninger
dialog-filter-markdown = Markdown
dialog-choose-signatures = Vælg mappen til underskrifter
dialog-choose-versions = Vælg mappen til versionshistorik

## Settings, continued

settings-language = Sprog
settings-language-system = Systemstandard: { $language }
settings-input-language = Indtastningssprog
settings-input-language-system = Følg tastaturlayoutet
settings-input-language-note = Bestemmer, hvilken side et tomt tekstfelt starter i. Tekst, du skriver, beholder sin egen retning.
settings-appearance-system = System
settings-appearance-light = Lys
settings-appearance-dark = Mørk
settings-system-accent-note = Farverne er dannet ud fra systemets accentfarve.
settings-accent-chosen-note = Farverne er dannet ud fra den farve, der er valgt nedenfor.
settings-animations = Animationer
settings-animations-note = Glidende linjer og paneler, glidende sider og menuer og dialoger, der toner blødt frem.
settings-animations-reduced = Slået fra, mens systemet beder om reduceret bevægelse.
settings-recent-previews = Vis forhåndsvisninger af seneste filer
settings-recent-previews-note = Et lille billede af hver seneste PDF eller billede i startvinduet. Slået fra viser rækkerne deres types felt, og ingen seneste fil bliver læst.
settings-storage-signatures = Mappe til underskrifter
settings-storage-versions = Mappe til versionshistorik
settings-storage-bookmarks = Fil til bogmærker
settings-storage-apply = Anvend
settings-storage-choose = Vælg…
settings-storage-note = Filer, der allerede ligger et gammelt sted, bliver der; flyt dem, hvis du vil bruge dem fortsat. Indstillingerne for Cove gemmes i { $file }.
settings-save-failed = Indstillingerne kunne ikke gemmes: { $error }
settings-full-path = Brug en fuld sti, f.eks. C:\Cove.
settings-path-is-folder = { $path } er en mappe, ikke en fil.
settings-folder-missing = Mappen { $path } findes ikke. Opret den først, eller vælg en.
settings-path-is-file = { $path } er en fil, ikke en mappe.
settings-cannot-write = Cove kan ikke skrive i { $path }: { $error }.

## Export dialog

export-title = Eksporter
export-format = Format
export-quality = Kvalitet
export-size = Størrelse
export-choose = Eksporter…
export-menu-export = Eksporter…
export-menu-print = Udskriv…
export-format-webp = WebP (uden tab)
export-format-unknown = billede
export-quality-low = Lav
export-quality-medium = Middel
export-quality-high = Høj
export-quality-best = Bedst
export-size-actual = Faktisk størrelse
export-size-scale = { $scale }×
export-size-pixels = { $width } × { $height } pixels
export-dialog-failed = Dialogen Gem kunne ikke vises: { $error }
export-done = { $path } er eksporteret
export-failed = Kunne ikke eksportere: { $error }
export-stopped = eksporten stoppede

## Image window

image-marked-no-edit = Billeder med markeringer kan ikke redigeres. Eksporter for at beholde markeringerne, eller slet dem og luk markeringslinjen.
image-loading-stopped = indlæsningen stoppede
image-reverting-stopped = gendannelsen stoppede
image-rendering-stopped = gengivelsen stoppede
image-saving-stopped = lagringen stoppede
image-markup-stopped = markeringen stoppede
image-no-version-store = Intet sted at gemme versioner
image-revert-failed = Kunne ikke gendanne: { $error }
image-read-failed = { $path } kunne ikke læses: { $error }
image-keep-original-failed = Den oprindelige version kunne ikke bevares: { $error }
image-save-failed = { $path } kunne ikke gemmes: { $error }
image-markup-start-failed = Markeringen kunne ikke startes: { $error }
image-cannot-edit = Animationer og SVG-tegninger kan ikke redigeres.
image-mark-up-wait = Vent, til redigeringen er færdig, og tilføj derefter markeringer.
image-crop-needs-selection = Træk først en markering (værktøjet Vælg), og beskær derefter.
image-size-needed = Angiv en bredde og højde i pixels.
image-cannot-save-format = Ændringer i “{ $name }” kan ikke gemmes i filens format. Brug Eksporter ({ $keys }).
image-cannot-save-format-unbound = Ændringer i “{ $name }” kan ikke gemmes i filens format. Brug Eksporter.
image-cannot-export-animation = Animationer kan endnu ikke eksporteres.
image-drop-pages = Sider kan slippes på et dokument.
image-drag-failed = Trækningen kunne ikke startes.
image-picture-save-failed = Billedet kunne ikke gemmes i mappen Overførsler.
image-open-failed = Cove kan ikke åbne dette billede
image-opening = Åbner…
image-name-mismatch-title = Navnet passer ikke til formatet
image-name-mismatch = “{ $name }” bliver gemt som en { $format }-fil, men navnet slutter på .{ $extension }. Andre apps kan muligvis ikke åbne den.
image-name-mismatch-no-extension = “{ $name }” bliver gemt som en { $format }-fil, men navnet har ingen filtype. Andre apps kan muligvis ikke åbne den.
image-choose-again = Vælg igen
image-save-as-is = Gem som den er
image-dimensions = { $width } × { $height }
image-frame-position = enkeltbillede { $current } af { $total }
image-position = { $current } af { $total }
image-fit = Tilpas til vindue
image-undo = Fortryd
image-redo = Gentag
image-inspector = Inspektør
image-adjust-color = Juster farve
image-adjust-size = Juster størrelse
image-exposure = Eksponering
image-contrast = Kontrast
image-saturation = Mætning
image-temperature = Temperatur
image-tint = Nuance
image-sepia = Sepia
image-sharpness = Skarphed
image-levels = Niveauer
image-black-point = Sortpunkt
image-midtones = Mellemtoner
image-white-point = Hvidpunkt
image-reset-all = Nulstil alt
image-current-size = Nuværende størrelse: { $width } × { $height } pixels
image-width = Bredde
image-height = Højde
image-scale-proportionally = Skaler proportionalt
image-resize = Skift størrelse
image-inspector-loading = Indlæser…
image-file = Fil
image-format = Format
image-dimensions-label = Dimensioner
image-pixels = { $width } × { $height } pixels
image-no-camera = Ingen kameraoplysninger.
image-location = Placering
image-remove-location = Fjern placeringsoplysninger
image-no-location = Ingen placeringsoplysninger.
image-keywords-description = Nøgleord og beskrivelse
image-keywords-hint = Nøgleord adskilt af kommaer
image-description = Beskrivelse
image-keywords-unsupported = Nøgleord kan gemmes i JPEG-, PNG- og WebP-filer.
image-revert-to = Gendan til
image-no-versions = Ingen tidligere versioner.
image-revert = Gendan
image-close-title = Luk uden at eksportere markeringerne?
image-close-body = { $count ->
    [one] Markeringer på et billede findes kun, mens dets vindue er åbent. Eksporter billedet for at beholde dem: Markeringerne tegnes ind i den kopi, du gemmer.
   *[other] Markeringer på billeder findes kun, mens deres vindue er åbent. Eksporter hvert billede for at beholde dem: Markeringerne tegnes ind i den kopi, du gemmer.
}
image-close-anyway = Luk alligevel

## Markdown

markdown-reading-stopped = læsningen stoppede
markdown-read-failed = Cove kan ikke læse denne fil
markdown-draw-failed = Dokumentet kunne ikke tegnes
markdown-export-size = Hele dokumentet, { $width } × { $height } pixels
markdown-match = { $current } af { $total }
markdown-search = Søg
markdown-inspector = Inspektør
markdown-file = Fil
markdown-document = Dokument
markdown-words = Ord
markdown-lines = Linjer
markdown-pictures = Billeder

## Image details

image-meta-camera = Kamera
image-meta-exposure = Eksponering
image-meta-image = Billede
image-meta-make = Mærke
image-meta-model = Model
image-meta-lens = Objektiv
image-meta-exposure-time = Lukkertid
image-meta-f-number = Blænde
image-meta-iso = ISO
image-meta-focal-length = Brændvidde
image-meta-exposure-bias = Eksponeringskorrektion
image-meta-flash = Blitz
image-meta-date-taken = Optagelsesdato
image-meta-orientation = Retning
image-meta-color-space = Farverum
image-meta-software = Software
image-meta-artist = Fotograf
image-meta-copyright = Ophavsret
image-meta-seconds = { $value } s
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
image-meta-orientation-value = { $value ->
    [1] Normal
    [2] Spejlvendt vandret
    [3] Roteret 180°
    [4] Spejlvendt lodret
    [5] Spejlvendt vandret, roteret 90° mod uret
    [6] Roteret 90° med uret
    [7] Spejlvendt vandret, roteret 90° med uret
    [8] Roteret 90° mod uret
   *[other] Ukendt ({ $value })
}
image-meta-flash-value = { $fired ->
    [yes] Udløst
   *[no] Ikke udløst
}{ $mode ->
    [on] , tvunget til
    [off] , fra
    [auto] , auto
   *[unknown] {""}
}{ $redeye ->
    [yes] , rødøjereduktion
   *[no] {""}
}
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Ukalibreret
   *[other] Andet ({ $code })
}

## Errors

error-pdf-open = dokumentet kan ikke åbnes: { $detail }
error-pdf-page-out-of-range = side { $page } findes ikke
error-pdf-password-protected = dokumentet er beskyttet med en adgangskode; åbn det, og kopier dets sider i stedet
error-pdf-no-pages = ingen sider at udtrække
error-pdf-crop-outside = beskæringsområdet ligger uden for siden
error-pdf-closed = dokumentet er lukket
error-pdf-saved-unreadable = det gemte dokument kan ikke længere åbnes
error-image-read = filen kan ikke læses: { $detail }
error-image-invalid = billedet er beskadiget eller ugyldigt: { $detail }
error-image-unsupported = { $format }-billeder understøttes ikke endnu
error-image-encode = billedet kan ikke kodes: { $detail }
error-exif-malformed = EXIF-dataene er ugyldige
error-settings-read = indstillingerne kan ikke læses: { $detail }
error-settings-invalid = ugyldige indstillinger: { $detail }
error-remove-location = placeringen kunne ikke fjernes: { $error }
error-location-unsupported = placeringsoplysninger kan fjernes fra JPEG-, PNG-, WebP- og TIFF-filer
error-xmp-unsupported = nøgleord og beskrivelser kan kun gemmes i JPEG-, PNG- og WebP-filer

## Formats

format-camera-raw = Kamera-RAW

## The menu

menu-about = Om Cove
menu-settings = Indstillinger…
menu-quit = Afslut
menu-file = Filer
menu-open = Åbn…
menu-clear-recent = Ryd menu
menu-close = Luk vindue
menu-export = Eksporter…
menu-share = Del
menu-print = Udskriv…
menu-edit = Rediger
menu-undo = Fortryd
menu-redo = Gentag
menu-cut = Klip
menu-copy = Kopier
menu-paste = Indsæt
menu-select-all = Vælg alt
menu-find = Find
menu-find-next = Find næste
menu-find-previous = Find forrige
menu-view = Vis
menu-hide-sidebar = Skjul sidepanel
menu-thumbnails = Miniaturer
menu-contents = Indholdsfortegnelse
menu-notes = Fremhævninger og noter
menu-bookmarks = Bogmærker
menu-zoom-in = Zoom ind
menu-zoom-out = Zoom ud
menu-actual-size = Faktisk størrelse
menu-zoom-to-fit = Zoom til tilpasning
menu-inspector = Vis inspektør
menu-slideshow = Lysbilledshow
menu-full-screen = Fuld skærm
menu-go = Gå
menu-next-page = Næste side
menu-previous-page = Forrige side
menu-go-to-page = Gå til side…
menu-bookmark = Tilføj bogmærke
menu-tools = Værktøjer
menu-markup = Vis markeringslinje
menu-rotate-left = Roter mod venstre
menu-rotate-right = Roter mod højre
menu-crop = Beskær
menu-adjust-color = Juster farve…
menu-window = Vindue
menu-minimize = Minimer
menu-zoom = Maksimer

## Outside control

settings-tab-general = Generelt
settings-tab-agents = Agenter
settings-allow-outside-control = Tillad ekstern styring
settings-allow-outside-control-note = AI-agenter kan læse og ændre dine filer i Cove via Cove --mcp. Cove spørger før hver ny agent.
settings-allowed-agents = Tilladt: { $agents }
settings-forget-agents = Glem
agent-prompt-title = Vil du give { $agent } lov til at styre Cove?
agent-prompt-body = { $agent } beder om at bruge Coves eksterne styring til at læse dine åbne filer og ændre dem. Du kan slå ekstern styring fra i Indstillinger.
agent-prompt-allow = Tillad
agent-prompt-deny = Tillad ikke
settings-ask-before-note = Spørg, før en agent:
settings-ask-reading = Læser en fil
settings-ask-viewing = Ændrer visningen eller et vindue
settings-ask-marking-up = Tilføjer markeringer til en fil
agent-ask-read = Vil du lade { $agent } læse denne fil?
agent-ask-view = Vil du lade { $agent } ændre visningen?
agent-ask-markup = Vil du lade { $agent } tilføje markeringer til denne fil?
agent-ask-body = { $agent } beder om at bruge “{ $tool }”. I Indstillinger vælger du, hvad Cove spørger om.

## The assistant

settings-tab-assistant = Assistent
settings-assistant-none = Ingen modeller endnu. Tilføj en nedenfor: en lokal model, som Ollamas, bliver på denne computer; en cloudmodel kræver en API-nøgle fra udbyderen.
settings-assistant-in-use = I brug
settings-assistant-use = Brug
settings-assistant-remove = Fjern
settings-assistant-add = Tilføj en model
settings-assistant-compatible = OpenAI-kompatibel server
settings-assistant-model = Model, f.eks. { $example }
settings-assistant-key = API-nøgle
settings-assistant-address = Adresse, f.eks. { $example }
settings-assistant-context = Kontekst
settings-assistant-context-size = { $thousands }K tokens
settings-assistant-context-note = Mere lader assistenten læse mere af en fil i én chat, men modellen bruger mere hukommelse og svarer måske langsommere.
settings-assistant-add-button = Tilføj
settings-assistant-use-key = Fortsæt
settings-assistant-key-where = Opret en nøgle på webstedet for { $provider }, og indsæt den her.
settings-assistant-get-key = Få en API-nøgle
settings-assistant-key-kept = Din nøgle til { $provider } opbevares i systemets nøglering.
settings-assistant-change-key = Skift nøgle
settings-assistant-key-refused = { $provider } afviste denne nøgle. Tjek, at den blev kopieret helt og fra den rigtige konto.
settings-assistant-found-at = { $provider } kører på { $address }.
settings-assistant-no-server = Cove fandt ingen kørende { $provider } på denne computer. Start den, eller angiv dens adresse nedenfor.
settings-assistant-get-server = Hent { $provider }
settings-assistant-look-again = Søg igen
settings-assistant-other-address = Brug en anden adresse
settings-assistant-looking = Søger efter modeller…
settings-assistant-found-none = { $provider } har ingen modeller endnu. Hent en med den, og søg så igen.
settings-assistant-recommended = Anbefalet
settings-assistant-uses-tools = Bruger værktøjer
settings-assistant-sees = Ser billeder
settings-assistant-no-tools = Kan ikke bruge værktøjer, som assistenten har brug for
settings-assistant-added-tag = Tilføjet
settings-assistant-trying = Prøver…
settings-assistant-fix-it = Åbn siden
settings-assistant-added = { $model } svarede og er tilføjet.
settings-assistant-key-needed = Denne model kræver en API-nøgle.
settings-assistant-key-failed = Nøglen kunne ikke gemmes i nøgleringen: { $error }
assistant-title = Assistent
assistant-new-chat = Ny chat
assistant-ask = Spørg om denne fil
assistant-send = Send
assistant-stop = Stop
assistant-thinking = Tænker…
assistant-thoughts = Tanker
assistant-running = Kører…
assistant-stopped = Stoppet.
assistant-compacting = Opsummerer den tidligere del af chatten
assistant-compacted = Chatten var ved at blive for lang til, at { $model } kan læse den på én gang, så den tidligere del er blevet opsummeret. Assistenten læser måske nogle sider igen.
assistant-shortened = Chatten var for lang til, at { $model } kan læse den på én gang, så tidligere værktøjsresultater er udeladt. Assistenten læser måske nogle sider igen.
assistant-no-model = Tilføj først en model i Indstillinger.
assistant-add-model = Assistenten skal bruge en model: en cloudmodel med dens API-nøgle eller en lokal model.
assistant-open-settings = Tilføj en model
assistant-switched = Taler nu med { $model }.
assistant-add-another = Tilføj en model…
assistant-group-local = { $provider } på denne computer
assistant-group-remote = { $provider } på { $host }
assistant-problem-context = Samtalen kan ikke længere være i det, { $model } kan læse på én gang. Start en ny chat, eller vælg en model, der kan læse mere.
assistant-problem-key = { $provider } afviste API-nøglen. Tjek den i Indstillinger.
assistant-problem-rate = { $provider } beder dig sætte tempoet ned. Prøv igen om lidt.
assistant-problem-rate-said = { $provider } beder dig sætte tempoet ned: { $message }
assistant-problem-credit = { $provider } siger, at kontoen ikke har nogen saldo. På en ny konto skal saldoen først fyldes op på webstedet for { $provider }, før nøglen virker; prøv derefter igen.
assistant-problem-model = { $provider } har ingen model med navnet { $model }. Tjek navnet i Indstillinger.
assistant-problem-unavailable = { $provider } er optaget eller har problemer. Prøv igen om lidt.
assistant-problem-unreachable = Cove kunne ikke nå { $provider }. Tjek din forbindelse, eller om serveren kører.
assistant-problem-refused = { $model } afslog at svare.
assistant-problem-other = { $model } svarede ikke: { $message }
pdf-look-up = Slå “{ $text }” op (Google)
pdf-open-link = Åbn link
