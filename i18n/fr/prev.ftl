# The English, i18n/en/prev.ftl, says what each message is for. What is missing here shows in English.

## Language

language-name = Français

## Common

common-cancel = Annuler
common-close = Fermer
common-save = Enregistrer

## Settings

settings-title = Réglages
settings-appearance = Apparence
settings-colors = Couleurs
settings-windows = Fenêtres
settings-default-app = App par défaut
settings-default-app-label = Ouvrir les fichiers avec Cove
settings-default-app-note = Windows ne permet de choisir les apps par défaut que dans ses propres Paramètres. Ceci y ouvre la page de Cove.
settings-default-app-status = { $set } types de fichiers sur { $total } s’ouvrent avec Cove.
settings-default-app-button = Définir par défaut
settings-default-app-failed = Impossible de définir Cove par défaut : { $error }
settings-storage = Stockage
settings-version = Cove { $version } ({ $build })

## Markup toolbar

markup-tool-select = Sélectionner
markup-tool-area = Sélection rectangulaire
markup-tool-highlight = Surligner
markup-tool-note = Note
markup-tool-sign = Signer
markup-tool-redact = Caviarder
markup-apply-redactions = Appliquer les caviardages
markup-shape-style = Style de forme
markup-border-color = Couleur de bordure
markup-fill-color = Couleur de remplissage
markup-text-style = Style de texte
markup-text-bold = Gras
markup-text-italic = Italique
markup-text-box-color = Couleur de la zone
markup-delete = Supprimer
markup-undo = Annuler
markup-redo = Rétablir

## Markup menus

markup-shape-rectangle = Rectangle
markup-shape-rounded-rectangle = Rectangle arrondi
markup-shape-oval = Ovale
markup-shape-line = Ligne
markup-shape-arrow = Flèche
markup-shape-star = Étoile
markup-shape-polygon = Polygone
markup-shape-speech-bubble = Bulle de dialogue
markup-shape-loupe = Loupe
markup-shape-mask = Masque
markup-style-highlight = Surlignage
markup-style-underline = Soulignement
markup-style-strikethrough = Barré
markup-style-squiggly = Ondulé
markup-menu-color = Couleur
markup-menu-font = Police
markup-menu-size = Taille
markup-menu-alignment = Alignement
markup-line-width = { $width } pt
markup-dashed = Tirets

## Notes

markup-kind-note = Note
markup-kind-text-box = Zone de texte
markup-kind-stamp = Tampon
markup-kind-redaction = Caviardage
markup-kind-shape = Forme
markup-note-done = Terminé
markup-note-placeholder = Saisissez une note
markup-notes-empty = Aucun surlignage ni note
markup-notes-empty-hint = Les surlignages, notes et zones de texte apparaissent ici.
markup-notes-page = Page { $page }

## Markup errors

markup-change-failed = Impossible de modifier le document : { $error }
markup-copy-area-failed = Impossible de copier la zone : { $error }
markup-document-closed = le document a été fermé
markup-render-area-failed = impossible d’afficher la zone
markup-copy-stopped = la copie s’est interrompue

## Signatures

signature-menu-empty = Aucune signature pour l’instant.
signature-delete = Supprimer la signature
signature-create = Créer une signature…
signature-dialog-title = Créer une signature
signature-tab-draw = Dessiner
signature-tab-type = Saisir
signature-tab-image = Image
signature-draw-hint = Signez sur la ligne avec la souris, un stylet ou le pavé tactile.
signature-your-name = Votre nom
signature-image-hint = Choisissez une photo ou une numérisation de votre signature sur papier blanc.
signature-choose-image = Choisir une image…
signature-description = Description, par exemple Nom complet ou Initiales
signature-clear = Effacer
signature-ink = Encre
signature-thickness = Épaisseur
signature-sign-first = Signez d’abord, puis enregistrez.
signature-default-name = Signature { $number }
signature-change-failed = Impossible de modifier les signatures : { $error }
signature-removing-stopped = la suppression s’est interrompue
signature-saving-stopped = l’enregistrement s’est interrompu
signature-reading-stopped = la lecture s’est interrompue
signature-not-an-image = ce fichier n’est pas une image que Cove peut lire
signature-no-frames = l’image ne contient aucune trame
signature-not-found = aucune signature trouvée dans l’image

## Dragging

drag-pages-need-document = Les pages peuvent être déposées sur un document.
drag-image-unsupported = Cove ne peut pas ouvrir cette image.
drag-area-failed = Impossible de faire glisser la zone : { $error }
drag-pages-failed = Impossible de faire glisser les pages : { $error }
drag-start-failed = Impossible de commencer le glisser-déposer.
drag-file-pages = Pages
drag-file-one-page = { $name } (page { $page })
drag-file-page-range = { $name } (pages { $first }–{ $last })
drag-file-image = Image

## PDF window

pdf-opening = Ouverture…
pdf-open-failed = Cove ne peut pas ouvrir ce document
pdf-no-pages = Le document ne contient aucune page.
pdf-document-closed = le document a été fermé
pdf-keep-original-failed = impossible de conserver la version d’origine : { $error }
pdf-save-failed = Impossible d’enregistrer : { $error }
pdf-nothing-to-paste = Il n’y a rien à coller.
pdf-pasting-stopped = le collage s’est interrompu
pdf-file-dialog-failed = Impossible d’afficher la zone de dialogue de fichier : { $error }
pdf-bookmarks-save-failed = Impossible d’enregistrer les signets : { $error }
pdf-bookmark-page = Page { $page }
pdf-password-protected = « { $name } » est protégé par un mot de passe
pdf-password = Mot de passe
pdf-password-wrong = Mot de passe incorrect. Réessayez.
pdf-unlock = Déverrouiller
pdf-sidebar = Barre latérale
pdf-page-of = sur { $count }
pdf-fit-page = Page entière
pdf-fit-width = Pleine largeur
pdf-view-two-pages = Deux pages
pdf-undo = Annuler
pdf-redo = Rétablir
pdf-rotate-left = Faire pivoter vers la gauche
pdf-rotate-right = Faire pivoter vers la droite
pdf-inspector = Inspecteur
pdf-markup = Annotation
pdf-search = Rechercher
pdf-searching = Recherche…
pdf-search-match = { $current } sur { $total }
pdf-search-match-more = { $current } sur { $total }+
pdf-inspector-file = Fichier
pdf-inspector-document = Document
pdf-inspector-pages = Pages
pdf-inspector-title = Titre
pdf-inspector-author = Auteur
pdf-inspector-subject = Sujet
pdf-inspector-keywords = Mots-clés
pdf-inspector-created = Création
pdf-inspector-modified = Modification
pdf-inspector-application = Application
pdf-inspector-producer = Producteur PDF
pdf-inspector-version = Version
pdf-inspector-security = Sécurité
pdf-inspector-not-encrypted = Non chiffré
pdf-inspector-encrypted = Chiffré ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } page
   *[other] { $count } pages
}
pdf-inspector-page-size = Taille de page
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } po)
pdf-loading = Chargement…
pdf-tab-pages = Pages
pdf-tab-contents = Table des matières
pdf-tab-notes = Surlignages et notes
pdf-tab-bookmarks = Signets
pdf-no-outline = Aucune table des matières
pdf-no-outline-detail = Ce document n’a pas de table des matières.
pdf-no-bookmarks = Aucun signet
pdf-no-bookmarks-detail = Appuyez sur { $keys } pour ajouter un signet à une page.
pdf-no-bookmarks-detail-unbound = Les pages avec un signet s’affichent ici.
pdf-remove-bookmark = Supprimer le signet

## Page editing

pages-insert-blank = Insérer une page vierge
pages-insert-file = Insérer depuis un fichier…
pages-copy = { $count ->
    [one] Copier la page
   *[other] Copier les pages
}
pages-paste = { $count ->
    [one] Coller la page
   *[other] Coller { $count } pages
}
pages-crop = Rogner selon la sélection
pages-select-all = Sélectionner toutes les pages
pages-delete = { $count ->
    [one] Supprimer la page
   *[other] Supprimer les pages
}
pages-apply-redactions = Appliquer les caviardages…
pages-no-copied = Aucune page copiée à coller.
pages-copied = { $count ->
    [one] { $count } page copiée.
   *[other] { $count } pages copiées.
}
pages-copy-failed = Impossible de copier les pages : { $error }
pages-reading-stopped = la lecture s’est interrompue
pages-read-failed = Impossible de lire le fichier : { $error }
pages-at-least-one = Un document doit contenir au moins une page.
pages-crop-needs-area = Choisissez d’abord une zone avec l’outil de sélection rectangulaire.
pages-change-failed = Impossible de modifier les pages : { $error }
pages-no-redactions = Il n’y avait aucun caviardage à appliquer.
pages-redactions-applied = { $count ->
    [one] { $count } caviardage appliqué.
   *[other] { $count } caviardages appliqués.
}
pages-forget-versions-failed = Impossible de supprimer les versions précédentes : { $error }
pages-redact-title = Appliquer les caviardages ?
pages-redact-body = { $count ->
    [one] Le texte, les images et les dessins situés sous la marque sont définitivement supprimés du document, et la marque devient un rectangle noir. Cette action est irréversible, et les versions précédentes de ce fichier conservées par Cove sont supprimées.
   *[other] Le texte, les images et les dessins situés sous les { $count } marques sont définitivement supprimés du document, et les marques deviennent des rectangles noirs. Cette action est irréversible, et les versions précédentes de ce fichier conservées par Cove sont supprimées.
}
pages-redact-apply = Appliquer

## PDF export

pages-export-title = Exporter
pages-export-format = Format
pages-export-reduce = Réduire la taille du fichier (images à 150 ppp)
pages-export-flatten = Aplatir les annotations et les champs de formulaire
pages-export-flatten-detail = Les annotations et les champs remplis sont intégrés aux pages et ne peuvent plus être modifiés. Les marques de caviardage pas encore appliquées sont omises.
pages-export-encrypt = Chiffrer avec un mot de passe
pages-export-password = Mot de passe
pages-export-verify-password = Confirmer le mot de passe
pages-export-resolution = Résolution
pages-export-dpi = { $dpi } ppp
pages-export-quality = Qualité
pages-export-quality-low = Faible
pages-export-quality-medium = Moyenne
pages-export-quality-high = Élevée
pages-export-quality-best = Optimale
pages-export-one-file = Toutes les pages sont placées dans un seul fichier.
pages-export-file-per-page = Chaque page est enregistrée dans son propre fichier, numéroté d’après le nom choisi.
pages-export-selected-only = { $count ->
    [one] Uniquement la page sélectionnée
   *[other] Uniquement les { $count } pages sélectionnées
}
pages-export-choose = Exporter…
pages-export-no-password = Saisissez un mot de passe.
pages-export-password-mismatch = Les mots de passe ne correspondent pas.
pages-export-file-name = { $name } (exporté)
pages-export-untitled = document
pages-export-same-file = Exportez vers un autre fichier ; ce document est enregistré automatiquement.
pages-export-exporting = Exportation de « { $name } »…
pages-export-done = « { $name } » exporté.
pages-export-done-images = { $count } images exportées.
pages-export-failed = Impossible d’exporter : { $error }
pages-export-stopped = l’exportation s’est interrompue

## Start window

app-start-open = Ouvrir…
app-viewer-missing = { $kind } : ce visualiseur n’est pas encore disponible.
app-cannot-open = Cove ne peut pas ouvrir ce type de fichier.
app-cannot-read = Cove ne peut pas lire ce fichier : { $error }
app-kind-pdf = Document PDF
app-kind-image = Image { $format }
app-kind-svg = Dessin SVG
app-kind-markdown = Document Markdown
app-file-dialog-failed = Impossible d’afficher la zone de dialogue de fichier : { $error }

## Actions

action-open = Ouvrir
action-settings = Réglages

## Toolbar

app-toolbar-more = Plus

## File facts

app-fact-name = Nom
app-fact-folder = Dossier
app-fact-size = Taille
app-fact-modified = Modification
app-size-bytes = { $count ->
    [one] { $count } octet
   *[other] { $count } octets
}
app-size-kb = { $size } Ko
app-size-mb = { $size } Mo
app-size-gb = { $size } Go
app-size-tb = { $size } To

## Links and clipboard

app-link-open-failed = Impossible d’ouvrir { $uri } : { $error }
app-copy-no-pixels = la zone ne contient aucun pixel
app-clipboard-open-failed = Impossible d’ouvrir le presse-papiers : { $error }

## Printing

print-failed = Impossible d’imprimer : { $error }
print-stopped = L’impression s’est interrompue
print-no-window = Impossible d’imprimer : aucune fenêtre où afficher la zone de dialogue d’impression
print-dialog-failed = Impossible d’afficher la zone de dialogue d’impression : { $error }
print-job-not-started = l’imprimante n’a pas démarré la tâche
print-printer-stopped = l’imprimante s’est arrêtée

## File dialogs

dialog-open = Ouvrir
dialog-filter-all = Tous les fichiers pris en charge
dialog-filter-pdf = Documents PDF
dialog-filter-images = Images
dialog-filter-svg = Dessins SVG
dialog-filter-markdown = Markdown
dialog-choose-signatures = Choisir le dossier des signatures
dialog-choose-versions = Choisir le dossier de l’historique des versions

## Settings, continued

settings-language = Langue
settings-language-system = Langue du système : { $language }
settings-input-language = Langue de saisie
settings-input-language-system = Suivre la disposition du clavier
settings-input-language-note = Définit le côté où commence un champ de texte vide. Le texte saisi garde son propre sens d’écriture.
settings-appearance-system = Système
settings-appearance-light = Clair
settings-appearance-dark = Sombre
settings-system-accent-note = Les couleurs sont dérivées de la couleur d’accentuation du système.
settings-accent-chosen-note = Les couleurs sont dérivées de la couleur choisie ci-dessous.
settings-animations = Animations
settings-animations-note = Barres, panneaux et pages qui glissent, menus et zones de dialogue qui apparaissent en fondu.
settings-animations-reduced = Désactivées tant que le système demande de réduire les animations.
settings-recent-previews = Afficher les aperçus des fichiers récents
settings-recent-previews-note = Une petite image de chaque PDF ou image récente dans la fenêtre d’accueil. Désactivé, les lignes affichent la vignette de leur type et aucun fichier récent n’est lu.
settings-storage-signatures = Dossier des signatures
settings-storage-versions = Dossier de l’historique des versions
settings-storage-bookmarks = Fichier des signets
settings-storage-apply = Appliquer
settings-storage-choose = Choisir…
settings-storage-note = Les fichiers déjà stockés à l’ancien emplacement y restent ; déplacez-les pour continuer à les utiliser. Les réglages de Cove sont enregistrés dans { $file }.
settings-save-failed = Impossible d’enregistrer les réglages : { $error }
settings-full-path = Utilisez un chemin complet, par exemple C:\Cove.
settings-path-is-folder = { $path } est un dossier, pas un fichier.
settings-folder-missing = Le dossier { $path } n’existe pas. Créez-le d’abord, ou choisissez-en un.
settings-path-is-file = { $path } est un fichier, pas un dossier.
settings-cannot-write = Cove ne peut pas écrire dans { $path } : { $error }.

## Export dialog

export-title = Exporter
export-format = Format
export-quality = Qualité
export-size = Taille
export-choose = Exporter…
export-menu-export = Exporter…
export-menu-print = Imprimer…
export-format-webp = WebP (sans perte)
export-format-unknown = image
export-quality-low = Faible
export-quality-medium = Moyenne
export-quality-high = Élevée
export-quality-best = Optimale
export-size-actual = Taille réelle
export-size-scale = { $scale }×
export-size-pixels = { $width } × { $height } pixels
export-dialog-failed = Impossible d’afficher la zone de dialogue d’enregistrement : { $error }
export-done = Exporté vers { $path }
export-failed = Impossible d’exporter : { $error }
export-stopped = l’exportation s’est interrompue

## Image window

image-marked-no-edit = Les images annotées ne peuvent pas être modifiées. Exportez l’image pour garder les annotations, ou supprimez-les et fermez la barre d’outils Annotation.
image-loading-stopped = le chargement s’est interrompu
image-reverting-stopped = la restauration s’est interrompue
image-rendering-stopped = le rendu s’est interrompu
image-saving-stopped = l’enregistrement s’est interrompu
image-markup-stopped = l’annotation s’est interrompue
image-no-version-store = Aucun emplacement pour conserver les versions
image-revert-failed = Impossible de restaurer : { $error }
image-read-failed = Impossible de lire { $path } : { $error }
image-keep-original-failed = Impossible de conserver la version d’origine : { $error }
image-save-failed = Impossible d’enregistrer { $path } : { $error }
image-markup-start-failed = Impossible de lancer l’annotation : { $error }
image-cannot-edit = Les animations et les dessins SVG ne peuvent pas être modifiés.
image-mark-up-wait = Attendez la fin de la modification, puis annotez.
image-crop-needs-selection = Faites d’abord glisser une sélection (outil Sélectionner), puis rognez.
image-size-needed = Saisissez une largeur et une hauteur en pixels.
image-cannot-save-format = Les modifications de « { $name } » ne peuvent pas être enregistrées dans ce format. Utilisez Exporter ({ $keys }).
image-cannot-save-format-unbound = Les modifications de « { $name } » ne peuvent pas être enregistrées dans ce format. Utilisez Exporter.
image-cannot-export-animation = Les animations ne peuvent pas encore être exportées.
image-drop-pages = Les pages peuvent être déposées sur un document.
image-drag-failed = Impossible de commencer le glisser-déposer.
image-picture-save-failed = Impossible d’enregistrer l’image dans votre dossier Téléchargements.
image-open-failed = Cove ne peut pas ouvrir cette image
image-opening = Ouverture…
image-name-mismatch-title = Le nom ne correspond pas au format
image-name-mismatch = « { $name } » sera enregistré au format { $format }, mais son nom se termine par .{ $extension }. D’autres apps risquent de ne pas pouvoir l’ouvrir.
image-name-mismatch-no-extension = « { $name } » sera enregistré au format { $format }, mais son nom n’a pas d’extension. D’autres apps risquent de ne pas pouvoir l’ouvrir.
image-choose-again = Choisir à nouveau
image-save-as-is = Enregistrer tel quel
image-dimensions = { $width } × { $height }
image-frame-position = trame { $current } sur { $total }
image-position = { $current } sur { $total }
image-fit = Ajuster à la fenêtre
image-undo = Annuler
image-redo = Rétablir
image-inspector = Inspecteur
image-adjust-color = Ajuster la couleur
image-adjust-size = Ajuster la taille
image-exposure = Exposition
image-contrast = Contraste
image-saturation = Saturation
image-temperature = Température
image-tint = Teinte
image-sepia = Sépia
image-sharpness = Netteté
image-levels = Niveaux
image-black-point = Point noir
image-midtones = Tons moyens
image-white-point = Point blanc
image-reset-all = Tout réinitialiser
image-current-size = Taille actuelle : { $width } × { $height } pixels
image-width = Largeur
image-height = Hauteur
image-scale-proportionally = Redimensionner proportionnellement
image-resize = Redimensionner
image-inspector-loading = Chargement…
image-file = Fichier
image-format = Format
image-dimensions-label = Dimensions
image-pixels = { $width } × { $height } pixels
image-no-camera = Aucune information sur l’appareil photo.
image-location = Lieu
image-remove-location = Supprimer les informations de lieu
image-no-location = Aucune information de lieu.
image-keywords-description = Mots-clés et description
image-keywords-hint = Mots-clés, séparés par des virgules
image-description = Description
image-keywords-unsupported = Les mots-clés peuvent être enregistrés dans les fichiers JPEG, PNG et WebP.
image-revert-to = Revenir à
image-no-versions = Aucune version précédente.
image-revert = Restaurer
image-close-title = Fermer sans exporter les annotations ?
image-close-body = { $count ->
    [one] Les annotations d’une image ne sont conservées que tant que sa fenêtre est ouverte. Exportez l’image pour les garder : elles sont intégrées à la copie que vous enregistrez.
   *[other] Les annotations des images ne sont conservées que tant que leur fenêtre est ouverte. Exportez chaque image pour les garder : elles sont intégrées à la copie que vous enregistrez.
}
image-close-anyway = Fermer quand même

## Markdown

markdown-reading-stopped = la lecture s’est interrompue
markdown-read-failed = Cove ne peut pas lire ce fichier
markdown-draw-failed = Impossible d’afficher le document
markdown-export-size = Le document entier, { $width } × { $height } pixels
markdown-match = { $current } sur { $total }
markdown-search = Rechercher
markdown-inspector = Inspecteur
markdown-file = Fichier
markdown-document = Document
markdown-words = Mots
markdown-lines = Lignes
markdown-pictures = Images

## Image details

image-meta-camera = Appareil photo
image-meta-exposure = Exposition
image-meta-image = Image
image-meta-make = Marque
image-meta-model = Modèle
image-meta-lens = Objectif
image-meta-exposure-time = Temps de pose
image-meta-f-number = Ouverture
image-meta-iso = ISO
image-meta-focal-length = Focale
image-meta-exposure-bias = Correction d’exposition
image-meta-flash = Flash
image-meta-date-taken = Date de prise de vue
image-meta-orientation = Orientation
image-meta-color-space = Espace colorimétrique
image-meta-software = Logiciel
image-meta-artist = Auteur
image-meta-copyright = Copyright
image-meta-seconds = { $value } s
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
image-meta-orientation-value = { $value ->
    [1] Normale
    [2] Miroir horizontal
    [3] Rotation de 180°
    [4] Miroir vertical
    [5] Miroir horizontal, rotation de 90° dans le sens antihoraire
    [6] Rotation de 90° dans le sens horaire
    [7] Miroir horizontal, rotation de 90° dans le sens horaire
    [8] Rotation de 90° dans le sens antihoraire
   *[other] Inconnue ({ $value })
}
image-meta-flash-value = { $fired ->
    [yes] Déclenché
   *[no] Non déclenché
}{ $mode ->
    [on] , forcé
    [off] , désactivé
    [auto] , auto
   *[unknown] {""}
}{ $redeye ->
    [yes] , réduction des yeux rouges
   *[no] {""}
}
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Non calibré
   *[other] Autre ({ $code })
}

## Errors

error-pdf-open = impossible d’ouvrir le document : { $detail }
error-pdf-page-out-of-range = la page { $page } n’existe pas
error-pdf-password-protected = le document est protégé par un mot de passe ; ouvrez-le et copiez plutôt ses pages
error-pdf-no-pages = aucune page à extraire
error-pdf-crop-outside = la zone de rognage est en dehors de la page
error-pdf-closed = document fermé
error-pdf-saved-unreadable = le document enregistré ne s’ouvre plus
error-image-read = impossible de lire le fichier : { $detail }
error-image-invalid = l’image est endommagée ou non valide : { $detail }
error-image-unsupported = les images { $format } ne sont pas encore prises en charge
error-image-encode = impossible d’encoder l’image : { $detail }
error-exif-malformed = les données EXIF sont mal formées
error-settings-read = impossible de lire les réglages : { $detail }
error-settings-invalid = réglages non valides : { $detail }
error-remove-location = impossible de supprimer le lieu : { $error }
error-location-unsupported = les informations de lieu peuvent être supprimées des fichiers JPEG, PNG, WebP et TIFF
error-xmp-unsupported = les mots-clés et descriptions ne peuvent être enregistrés que dans les fichiers JPEG, PNG et WebP

## Formats

format-camera-raw = RAW d’appareil photo

## The menu

menu-about = À propos de Cove
menu-settings = Réglages…
menu-quit = Quitter
menu-file = Fichier
menu-open = Ouvrir…
menu-clear-recent = Effacer le menu
menu-close = Fermer la fenêtre
menu-export = Exporter…
menu-share = Partager
menu-print = Imprimer…
menu-edit = Édition
menu-undo = Annuler
menu-redo = Rétablir
menu-cut = Couper
menu-copy = Copier
menu-paste = Coller
menu-select-all = Tout sélectionner
menu-find = Rechercher
menu-find-next = Rechercher le suivant
menu-find-previous = Rechercher le précédent
menu-view = Affichage
menu-hide-sidebar = Masquer la barre latérale
menu-thumbnails = Vignettes
menu-contents = Table des matières
menu-notes = Surlignages et notes
menu-bookmarks = Signets
menu-zoom-in = Zoom avant
menu-zoom-out = Zoom arrière
menu-actual-size = Taille réelle
menu-zoom-to-fit = Zoom ajusté
menu-inspector = Afficher l’inspecteur
menu-slideshow = Diaporama
menu-full-screen = Plein écran
menu-go = Aller
menu-next-page = Page suivante
menu-previous-page = Page précédente
menu-go-to-page = Aller à la page…
menu-bookmark = Ajouter un signet
menu-tools = Outils
menu-markup = Afficher la barre d’outils Annotation
menu-rotate-left = Faire pivoter vers la gauche
menu-rotate-right = Faire pivoter vers la droite
menu-crop = Rogner
menu-adjust-color = Ajuster la couleur…
menu-window = Fenêtre
menu-minimize = Réduire
menu-zoom = Agrandir

## Outside control

settings-tab-general = Général
settings-tab-agents = Agents
settings-allow-outside-control = Autoriser le contrôle externe
settings-allow-outside-control-note = Les agents IA peuvent lire et modifier vos fichiers dans Cove, via Cove --mcp. Cove demande avant chaque nouvel agent.
settings-allowed-agents = Autorisés : { $agents }
settings-forget-agents = Oublier
agent-prompt-title = Autoriser { $agent } à contrôler Cove ?
agent-prompt-body = { $agent } demande à utiliser le contrôle externe de Cove, pour lire vos fichiers ouverts et les modifier. Vous pouvez désactiver le contrôle externe dans les Réglages.
agent-prompt-allow = Autoriser
agent-prompt-deny = Ne pas autoriser
settings-ask-before-note = Demander avant qu’un agent :
settings-ask-reading = Lise un fichier
settings-ask-viewing = Change l’affichage ou une fenêtre
settings-ask-marking-up = Annote un fichier
agent-ask-read = Autoriser { $agent } à lire ce fichier ?
agent-ask-view = Autoriser { $agent } à changer l’affichage ?
agent-ask-markup = Autoriser { $agent } à annoter ce fichier ?
agent-ask-body = { $agent } demande à utiliser « { $tool } ». Dans les Réglages, vous choisissez ce que Cove demande.

## The assistant

settings-tab-assistant = Assistant
settings-assistant-none = Aucun modèle pour l’instant. Ajoutez-en un ci-dessous : un modèle local, comme ceux d’Ollama, reste sur cet ordinateur ; un modèle dans le cloud nécessite une clé API de son fournisseur.
settings-assistant-in-use = Utilisé
settings-assistant-use = Utiliser
settings-assistant-remove = Supprimer
settings-assistant-add = Ajouter un modèle
settings-assistant-compatible = Serveur compatible avec OpenAI
settings-assistant-model = Modèle, par exemple { $example }
settings-assistant-key = Clé API
settings-assistant-address = Adresse, par exemple { $example }
settings-assistant-context = Contexte
settings-assistant-context-size = { $thousands } k tokens
settings-assistant-context-note = Un contexte plus grand permet à l’assistant de lire une plus grande partie d’un fichier dans une même discussion, mais le modèle prend plus de mémoire et peut répondre plus lentement.
settings-assistant-add-button = Ajouter
settings-assistant-use-key = Continuer
settings-assistant-key-where = Créez une clé sur le site { $provider } et collez-la ici.
settings-assistant-get-key = Obtenir une clé API
settings-assistant-key-kept = Votre clé { $provider } est conservée dans le trousseau du système.
settings-assistant-change-key = Changer de clé
settings-assistant-key-refused = { $provider } a refusé cette clé. Vérifiez qu’elle a été copiée en entier, depuis le bon compte.
settings-assistant-found-at = { $provider } fonctionne à l’adresse { $address }.
settings-assistant-no-server = Cove n’a trouvé aucun { $provider } en cours d’exécution sur cet ordinateur. Lancez-le, ou indiquez son adresse ci-dessous.
settings-assistant-get-server = Obtenir { $provider }
settings-assistant-look-again = Chercher à nouveau
settings-assistant-other-address = Utiliser une autre adresse
settings-assistant-looking = Recherche des modèles…
settings-assistant-found-none = { $provider } n’a encore aucun modèle. Téléchargez-en un avec { $provider }, puis cherchez à nouveau.
settings-assistant-recommended = Recommandé
settings-assistant-uses-tools = Utilise des outils
settings-assistant-sees = Voit les images
settings-assistant-no-tools = Ne peut pas utiliser d’outils, ce dont l’assistant a besoin
settings-assistant-added-tag = Ajouté
settings-assistant-trying = Essai…
settings-assistant-fix-it = Ouvrir la page
settings-assistant-added = { $model } a répondu et a été ajouté.
settings-assistant-key-needed = Ce modèle nécessite une clé API.
settings-assistant-key-failed = La clé n’a pas pu être conservée dans le trousseau : { $error }
assistant-title = Assistant
assistant-new-chat = Nouvelle discussion
assistant-ask = Posez une question sur ce fichier
assistant-send = Envoyer
assistant-stop = Arrêter
assistant-thinking = Réflexion…
assistant-thoughts = Réflexion
assistant-running = Exécution…
assistant-stopped = Arrêté.
assistant-compacting = Résumé du début de la discussion
assistant-compacted = La discussion devenait trop longue pour que { $model } la lise d'un coup, son début a donc été résumé. L'assistant relira peut-être certaines pages.
assistant-shortened = La discussion était trop longue pour que { $model } la lise d'un coup, les résultats précédents des outils ont donc été retirés. L'assistant relira peut-être certaines pages.
assistant-no-model = Ajoutez d’abord un modèle dans les Réglages.
assistant-add-model = L’assistant a besoin d’un modèle : un modèle dans le cloud avec sa clé API, ou un modèle local.
assistant-open-settings = Ajouter un modèle
assistant-switched = Vous discutez maintenant avec { $model }.
assistant-add-another = Ajouter un modèle…
assistant-group-local = { $provider } sur cet ordinateur
assistant-group-remote = { $provider } sur { $host }
assistant-problem-context = La conversation dépasse ce que { $model } peut lire en une fois. Commencez une nouvelle discussion, ou choisissez un modèle capable d’en lire davantage.
assistant-problem-key = { $provider } a refusé la clé API. Vérifiez-la dans les Réglages.
assistant-problem-rate = { $provider } demande de ralentir. Réessayez dans un instant.
assistant-problem-rate-said = { $provider } demande de ralentir : { $message }
assistant-problem-credit = { $provider } indique que le compte n’a pas de crédit. Un nouveau compte doit en acheter sur le site { $provider } avant que sa clé fonctionne ; réessayez ensuite.
assistant-problem-model = { $provider } n’a aucun modèle nommé { $model }. Vérifiez son nom dans les Réglages.
assistant-problem-unavailable = { $provider } est occupé ou rencontre des problèmes. Réessayez dans un instant.
assistant-problem-unreachable = Cove n’a pas pu joindre { $provider }. Vérifiez votre connexion, ou que le serveur est bien lancé.
assistant-problem-refused = { $model } a refusé de répondre.
assistant-problem-other = { $model } n’a pas répondu : { $message }
pdf-look-up = Rechercher « { $text } » (Google)
pdf-open-link = Ouvrir le lien
