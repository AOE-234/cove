# The English, i18n/en/prev.ftl, says what each message is for. What is missing here shows in English.

## Language

language-name = Español

## Common

common-cancel = Cancelar
common-close = Cerrar
common-save = Guardar

## Settings

settings-title = Ajustes
settings-appearance = Apariencia
settings-colors = Colores
settings-windows = Ventanas
settings-default-app = App predeterminada
settings-default-app-label = Abrir archivos con Cove
settings-default-app-note = Windows solo permite elegir las apps predeterminadas en su propia Configuración. Esto abre allí la página de Cove.
settings-default-app-status = { $set } de { $total } tipos de archivo se abren con Cove.
settings-default-app-button = Establecer como predeterminada
settings-default-app-failed = No se pudo establecer Cove como predeterminada: { $error }
settings-storage = Almacenamiento
settings-version = Cove { $version } ({ $build })

## Markup toolbar

markup-tool-select = Seleccionar
markup-tool-area = Selección rectangular
markup-tool-highlight = Resaltar
markup-tool-note = Nota
markup-tool-sign = Firmar
markup-tool-redact = Censurar
markup-apply-redactions = Aplicar censuras
markup-shape-style = Estilo de forma
markup-border-color = Color del borde
markup-fill-color = Color de relleno
markup-text-style = Estilo de texto
markup-text-bold = Negrita
markup-text-italic = Cursiva
markup-text-box-color = Color del cuadro
markup-delete = Eliminar
markup-undo = Deshacer
markup-redo = Rehacer

## Markup menus

markup-shape-rectangle = Rectángulo
markup-shape-rounded-rectangle = Rectángulo redondeado
markup-shape-oval = Óvalo
markup-shape-line = Línea
markup-shape-arrow = Flecha
markup-shape-star = Estrella
markup-shape-polygon = Polígono
markup-shape-speech-bubble = Bocadillo
markup-shape-loupe = Lupa
markup-shape-mask = Máscara
markup-style-highlight = Resaltado
markup-style-underline = Subrayado
markup-style-strikethrough = Tachado
markup-style-squiggly = Ondulado
markup-menu-color = Color
markup-menu-font = Tipo de letra
markup-menu-size = Tamaño
markup-menu-alignment = Alineación
markup-line-width = { $width } pt
markup-dashed = Discontinua

## Notes

markup-kind-note = Nota
markup-kind-text-box = Cuadro de texto
markup-kind-stamp = Sello
markup-kind-redaction = Censura
markup-kind-shape = Forma
markup-note-done = Listo
markup-note-placeholder = Escribe una nota
markup-notes-empty = No hay resaltados ni notas
markup-notes-empty-hint = Aquí aparecen los resaltados, las notas y los cuadros de texto.
markup-notes-page = Página { $page }

## Markup errors

markup-change-failed = No se ha podido cambiar el documento: { $error }
markup-copy-area-failed = No se ha podido copiar el área: { $error }
markup-document-closed = el documento se ha cerrado
markup-render-area-failed = no se ha podido representar el área
markup-copy-stopped = la copia se ha detenido

## Signatures

signature-menu-empty = Aún no hay firmas.
signature-delete = Eliminar firma
signature-create = Crear firma…
signature-dialog-title = Crear firma
signature-tab-draw = Dibujar
signature-tab-type = Escribir
signature-tab-image = Imagen
signature-draw-hint = Firma sobre la línea con el ratón, el lápiz o el trackpad.
signature-your-name = Tu nombre
signature-image-hint = Elige una foto o un escaneo de tu firma sobre papel blanco.
signature-choose-image = Elegir imagen…
signature-description = Descripción, como Nombre completo o Iniciales
signature-clear = Borrar
signature-ink = Tinta
signature-thickness = Grosor
signature-sign-first = Firma primero y luego guarda.
signature-default-name = Firma { $number }
signature-change-failed = No se han podido cambiar las firmas: { $error }
signature-removing-stopped = la eliminación se ha detenido
signature-saving-stopped = el guardado se ha detenido
signature-reading-stopped = la lectura se ha detenido
signature-not-an-image = ese archivo no es una imagen que Cove pueda leer
signature-no-frames = la imagen no tiene fotogramas
signature-not-found = no se ha encontrado ninguna firma en la imagen

## Dragging

drag-pages-need-document = Las páginas se pueden soltar en un documento.
drag-image-unsupported = Cove no puede abrir esta imagen.
drag-area-failed = No se ha podido arrastrar el área: { $error }
drag-pages-failed = No se han podido arrastrar las páginas: { $error }
drag-start-failed = No se ha podido empezar a arrastrar.
drag-file-pages = Páginas
drag-file-one-page = { $name } (página { $page })
drag-file-page-range = { $name } (páginas { $first }–{ $last })
drag-file-image = Imagen

## PDF window

pdf-opening = Abriendo…
pdf-open-failed = Cove no puede abrir este documento
pdf-no-pages = El documento no tiene páginas.
pdf-document-closed = el documento se ha cerrado
pdf-keep-original-failed = no se ha podido conservar la versión original: { $error }
pdf-save-failed = No se ha podido guardar: { $error }
pdf-nothing-to-paste = No hay nada que pegar.
pdf-pasting-stopped = el pegado se ha detenido
pdf-file-dialog-failed = No se ha podido mostrar el diálogo de archivos: { $error }
pdf-bookmarks-save-failed = No se han podido guardar los marcadores: { $error }
pdf-bookmark-page = Página { $page }
pdf-password-protected = “{ $name }” está protegido con contraseña
pdf-password = Contraseña
pdf-password-wrong = Contraseña incorrecta. Vuelve a intentarlo.
pdf-unlock = Desbloquear
pdf-sidebar = Barra lateral
pdf-page-of = de { $count }
pdf-fit-page = Ajustar a la página
pdf-fit-width = Ajustar al ancho
pdf-view-two-pages = Dos páginas
pdf-undo = Deshacer
pdf-redo = Rehacer
pdf-rotate-left = Girar a la izquierda
pdf-rotate-right = Girar a la derecha
pdf-inspector = Inspector
pdf-markup = Marcación
pdf-search = Buscar
pdf-searching = Buscando…
pdf-search-match = { $current } de { $total }
pdf-search-match-more = { $current } de { $total }+
pdf-inspector-file = Archivo
pdf-inspector-document = Documento
pdf-inspector-pages = Páginas
pdf-inspector-title = Título
pdf-inspector-author = Autor
pdf-inspector-subject = Asunto
pdf-inspector-keywords = Palabras clave
pdf-inspector-created = Creado
pdf-inspector-modified = Modificado
pdf-inspector-application = Aplicación
pdf-inspector-producer = Productor de PDF
pdf-inspector-version = Versión
pdf-inspector-security = Seguridad
pdf-inspector-not-encrypted = Sin cifrar
pdf-inspector-encrypted = Cifrado ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } página
   *[other] { $count } páginas
}
pdf-inspector-page-size = Tamaño de página
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } in)
pdf-loading = Cargando…
pdf-tab-pages = Páginas
pdf-tab-contents = Contenido
pdf-tab-notes = Resaltados y notas
pdf-tab-bookmarks = Marcadores
pdf-no-outline = Sin tabla de contenido
pdf-no-outline-detail = Este documento no tiene índice.
pdf-no-bookmarks = Sin marcadores
pdf-no-bookmarks-detail = Pulsa { $keys } para añadir un marcador a una página.
pdf-no-bookmarks-detail-unbound = Las páginas con marcador aparecen aquí.
pdf-remove-bookmark = Eliminar marcador

## Page editing

pages-insert-blank = Insertar página en blanco
pages-insert-file = Insertar desde archivo…
pages-copy = { $count ->
    [one] Copiar página
   *[other] Copiar páginas
}
pages-paste = { $count ->
    [one] Pegar página
   *[other] Pegar { $count } páginas
}
pages-crop = Recortar a la selección
pages-select-all = Seleccionar todas las páginas
pages-delete = { $count ->
    [one] Eliminar página
   *[other] Eliminar páginas
}
pages-apply-redactions = Aplicar censuras…
pages-no-copied = No hay páginas copiadas que pegar.
pages-copied = { $count ->
    [one] Se ha copiado { $count } página.
   *[other] Se han copiado { $count } páginas.
}
pages-copy-failed = No se han podido copiar las páginas: { $error }
pages-reading-stopped = la lectura se ha detenido
pages-read-failed = No se ha podido leer el archivo: { $error }
pages-at-least-one = Un documento necesita al menos una página.
pages-crop-needs-area = Primero elige un área con la herramienta de selección rectangular.
pages-change-failed = No se han podido cambiar las páginas: { $error }
pages-no-redactions = No había censuras que aplicar.
pages-redactions-applied = { $count ->
    [one] Se ha aplicado { $count } censura.
   *[other] Se han aplicado { $count } censuras.
}
pages-forget-versions-failed = No se han podido eliminar las versiones anteriores: { $error }
pages-redact-title = ¿Aplicar las censuras?
pages-redact-body = { $count ->
    [one] El texto, las imágenes y los dibujos bajo la marca se eliminan del documento para siempre, y la marca se convierte en un recuadro negro. Esta acción no se puede deshacer, y se eliminan las versiones anteriores de este archivo que Cove conserva.
   *[other] El texto, las imágenes y los dibujos bajo las { $count } marcas se eliminan del documento para siempre, y las marcas se convierten en recuadros negros. Esta acción no se puede deshacer, y se eliminan las versiones anteriores de este archivo que Cove conserva.
}
pages-redact-apply = Aplicar

## PDF export

pages-export-title = Exportar
pages-export-format = Formato
pages-export-reduce = Reducir el tamaño del archivo (imágenes a 150 ppp)
pages-export-flatten = Acoplar anotaciones y campos de formulario
pages-export-flatten-detail = Las marcas y los campos rellenados pasan a formar parte de las páginas y ya no se pueden editar. Las marcas de censura aún no aplicadas se omiten.
pages-export-encrypt = Cifrar con contraseña
pages-export-password = Contraseña
pages-export-verify-password = Verificar contraseña
pages-export-resolution = Resolución
pages-export-dpi = { $dpi } ppp
pages-export-quality = Calidad
pages-export-quality-low = Baja
pages-export-quality-medium = Media
pages-export-quality-high = Alta
pages-export-quality-best = Máxima
pages-export-one-file = Todas las páginas van en un solo archivo.
pages-export-file-per-page = Cada página se guarda en su propio archivo, numerado a partir del nombre que elijas.
pages-export-selected-only = { $count ->
    [one] Solo la página seleccionada
   *[other] Solo las { $count } páginas seleccionadas
}
pages-export-choose = Exportar…
pages-export-no-password = Introduce una contraseña.
pages-export-password-mismatch = Las contraseñas no coinciden.
pages-export-file-name = { $name } (exportado)
pages-export-untitled = documento
pages-export-same-file = Exporta a un archivo nuevo; este documento se guarda solo.
pages-export-exporting = Exportando “{ $name }”…
pages-export-done = Se ha exportado “{ $name }”.
pages-export-done-images = Se han exportado { $count } imágenes.
pages-export-failed = No se ha podido exportar: { $error }
pages-export-stopped = la exportación se ha detenido

## Start window

app-start-open = Abrir…
app-viewer-missing = { $kind }: este visor aún no está hecho.
app-cannot-open = Cove no puede abrir este tipo de archivo.
app-cannot-read = Cove no puede leer este archivo: { $error }
app-kind-pdf = Documento PDF
app-kind-image = Imagen { $format }
app-kind-svg = Dibujo SVG
app-kind-markdown = Documento Markdown
app-file-dialog-failed = No se ha podido mostrar el diálogo de archivos: { $error }

## Actions

action-open = Abrir
action-settings = Ajustes

## Toolbar

app-toolbar-more = Más

## File facts

app-fact-name = Nombre
app-fact-folder = Carpeta
app-fact-size = Tamaño
app-fact-modified = Modificado
app-size-bytes = { $count } bytes
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-open-failed = No se ha podido abrir { $uri }: { $error }
app-copy-no-pixels = el área no tiene píxeles
app-clipboard-open-failed = No se ha podido abrir el portapapeles: { $error }

## Printing

print-failed = No se ha podido imprimir: { $error }
print-stopped = La impresión se ha detenido
print-no-window = No se ha podido imprimir: no hay ninguna ventana sobre la que mostrar el diálogo de impresión
print-dialog-failed = No se ha podido mostrar el diálogo de impresión: { $error }
print-job-not-started = la impresora no ha iniciado el trabajo
print-printer-stopped = la impresora se ha detenido

## File dialogs

dialog-open = Abrir
dialog-filter-all = Todos los archivos compatibles
dialog-filter-pdf = Documentos PDF
dialog-filter-images = Imágenes
dialog-filter-svg = Dibujos SVG
dialog-filter-markdown = Markdown
dialog-choose-signatures = Elige la carpeta de firmas
dialog-choose-versions = Elige la carpeta del historial de versiones

## Settings, continued

settings-language = Idioma
settings-language-system = Predeterminado del sistema: { $language }
settings-input-language = Idioma de entrada
settings-input-language-system = Seguir la distribución del teclado
settings-input-language-note = Define el lado por el que empieza un campo de texto vacío. El texto que escribas mantiene su propia dirección.
settings-appearance-system = Sistema
settings-appearance-light = Claro
settings-appearance-dark = Oscuro
settings-system-accent-note = Los colores se crean a partir del color de acento del sistema.
settings-accent-chosen-note = Los colores se crean a partir del color elegido abajo.
settings-animations = Animaciones
settings-animations-note = Barras, paneles y páginas que se deslizan, y menús y diálogos que aparecen con un fundido suave.
settings-animations-reduced = Desactivadas mientras el sistema pida reducir el movimiento.
settings-recent-previews = Mostrar vistas previas de archivos recientes
settings-recent-previews-note = Una imagen pequeña de cada PDF o imagen reciente en la ventana de inicio. Desactivado, las filas muestran el icono de su tipo y no se lee ningún archivo reciente.
settings-storage-signatures = Carpeta de firmas
settings-storage-versions = Carpeta del historial de versiones
settings-storage-bookmarks = Archivo de marcadores
settings-storage-apply = Aplicar
settings-storage-choose = Elegir…
settings-storage-note = Los archivos ya guardados en una ubicación anterior se quedan allí; muévelos para seguir usándolos. Los ajustes de Cove se guardan en { $file }.
settings-save-failed = No se han podido guardar los ajustes: { $error }
settings-full-path = Usa una ruta completa, como C:\Cove.
settings-path-is-folder = { $path } es una carpeta, no un archivo.
settings-folder-missing = No existe la carpeta { $path }. Créala primero o elige otra.
settings-path-is-file = { $path } es un archivo, no una carpeta.
settings-cannot-write = Cove no puede escribir en { $path }: { $error }.

## Export dialog

export-title = Exportar
export-format = Formato
export-quality = Calidad
export-size = Tamaño
export-choose = Exportar…
export-menu-export = Exportar…
export-menu-print = Imprimir…
export-format-webp = WebP (sin pérdida)
export-format-unknown = imagen
export-quality-low = Baja
export-quality-medium = Media
export-quality-high = Alta
export-quality-best = Máxima
export-size-actual = Tamaño real
export-size-scale = { $scale }×
export-size-pixels = { $width } × { $height } píxeles
export-dialog-failed = No se ha podido mostrar el diálogo de guardado: { $error }
export-done = Se ha exportado { $path }
export-failed = No se ha podido exportar: { $error }
export-stopped = la exportación se ha detenido

## Image window

image-marked-no-edit = Las imágenes con marcas no se pueden editar. Exporta para conservar las marcas, o elimínalas y cierra la barra de marcación.
image-loading-stopped = la carga se ha detenido
image-reverting-stopped = la restauración se ha detenido
image-rendering-stopped = la representación se ha detenido
image-saving-stopped = el guardado se ha detenido
image-markup-stopped = la marcación se ha detenido
image-no-version-store = No hay dónde guardar versiones
image-revert-failed = No se ha podido restaurar: { $error }
image-read-failed = No se ha podido leer { $path }: { $error }
image-keep-original-failed = No se ha podido conservar la versión original: { $error }
image-save-failed = No se ha podido guardar { $path }: { $error }
image-markup-start-failed = No se ha podido iniciar la marcación: { $error }
image-cannot-edit = Las animaciones y los dibujos SVG no se pueden editar.
image-mark-up-wait = Espera a que termine la edición y luego marca.
image-crop-needs-selection = Primero arrastra una selección (herramienta Seleccionar) y luego recorta.
image-size-needed = Introduce un ancho y un alto en píxeles.
image-cannot-save-format = Los cambios en “{ $name }” no se pueden guardar en su formato. Usa Exportar ({ $keys }).
image-cannot-save-format-unbound = Los cambios en “{ $name }” no se pueden guardar en su formato. Usa Exportar.
image-cannot-export-animation = Las animaciones aún no se pueden exportar.
image-drop-pages = Las páginas se pueden soltar en un documento.
image-drag-failed = No se ha podido empezar a arrastrar.
image-picture-save-failed = No se ha podido guardar la imagen en tu carpeta Descargas.
image-open-failed = Cove no puede abrir esta imagen
image-opening = Abriendo…
image-name-mismatch-title = El nombre no coincide con el formato
image-name-mismatch = “{ $name }” se guardará como archivo { $format }, pero su nombre termina en .{ $extension }. Es posible que otras apps no lo abran.
image-name-mismatch-no-extension = “{ $name }” se guardará como archivo { $format }, pero su nombre no tiene extensión. Es posible que otras apps no lo abran.
image-choose-again = Elegir de nuevo
image-save-as-is = Guardar así
image-dimensions = { $width } × { $height }
image-frame-position = fotograma { $current } de { $total }
image-position = { $current } de { $total }
image-fit = Ajustar a la ventana
image-undo = Deshacer
image-redo = Rehacer
image-inspector = Inspector
image-adjust-color = Ajustar color
image-adjust-size = Ajustar tamaño
image-exposure = Exposición
image-contrast = Contraste
image-saturation = Saturación
image-temperature = Temperatura
image-tint = Tinte
image-sepia = Sepia
image-sharpness = Nitidez
image-levels = Niveles
image-black-point = Punto negro
image-midtones = Medios tonos
image-white-point = Punto blanco
image-reset-all = Restablecer todo
image-current-size = Tamaño actual: { $width } × { $height } píxeles
image-width = Ancho
image-height = Alto
image-scale-proportionally = Escalar proporcionalmente
image-resize = Redimensionar
image-inspector-loading = Cargando…
image-file = Archivo
image-format = Formato
image-dimensions-label = Dimensiones
image-pixels = { $width } × { $height } píxeles
image-no-camera = No hay información de la cámara.
image-location = Ubicación
image-remove-location = Eliminar información de ubicación
image-no-location = No hay información de ubicación.
image-keywords-description = Palabras clave y descripción
image-keywords-hint = Palabras clave, separadas por comas
image-description = Descripción
image-keywords-unsupported = Las palabras clave se pueden guardar en archivos JPEG, PNG y WebP.
image-revert-to = Volver a
image-no-versions = No hay versiones anteriores.
image-revert = Restaurar
image-close-title = ¿Cerrar sin exportar las marcas?
image-close-body = { $count ->
    [one] Las marcas de una imagen solo duran mientras su ventana está abierta. Exporta la imagen para conservarlas: las marcas se dibujan en la copia que guardes.
   *[other] Las marcas de las imágenes solo duran mientras su ventana está abierta. Exporta cada imagen para conservarlas: las marcas se dibujan en la copia que guardes.
}
image-close-anyway = Cerrar de todos modos

## Markdown

markdown-reading-stopped = la lectura se ha detenido
markdown-read-failed = Cove no puede leer este archivo
markdown-draw-failed = No se ha podido dibujar el documento
markdown-export-size = El documento completo, { $width } × { $height } píxeles
markdown-match = { $current } de { $total }
markdown-search = Buscar
markdown-inspector = Inspector
markdown-file = Archivo
markdown-document = Documento
markdown-words = Palabras
markdown-lines = Líneas
markdown-pictures = Imágenes

## Image details

image-meta-camera = Cámara
image-meta-exposure = Exposición
image-meta-image = Imagen
image-meta-make = Marca
image-meta-model = Modelo
image-meta-lens = Objetivo
image-meta-exposure-time = Tiempo de exposición
image-meta-f-number = Número f
image-meta-iso = ISO
image-meta-focal-length = Distancia focal
image-meta-exposure-bias = Compensación de exposición
image-meta-flash = Flash
image-meta-date-taken = Fecha de captura
image-meta-orientation = Orientación
image-meta-color-space = Espacio de color
image-meta-software = Software
image-meta-artist = Artista
image-meta-copyright = Derechos de autor
image-meta-seconds = { $value } s
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
image-meta-orientation-value = { $value ->
    [1] Normal
    [2] Reflejada horizontalmente
    [3] Girada 180°
    [4] Reflejada verticalmente
    [5] Reflejada horizontalmente, girada 90° en sentido antihorario
    [6] Girada 90° en sentido horario
    [7] Reflejada horizontalmente, girada 90° en sentido horario
    [8] Girada 90° en sentido antihorario
   *[other] Desconocida ({ $value })
}
image-meta-flash-value = { $fired ->
    [yes] Se disparó
   *[no] No se disparó
}{ $mode ->
    [on] , forzado
    [off] , desactivado
    [auto] , automático
   *[unknown] {""}
}{ $redeye ->
    [yes] , reducción de ojos rojos
   *[no] {""}
}
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Sin calibrar
   *[other] Otro ({ $code })
}

## Errors

error-pdf-open = no se puede abrir el documento: { $detail }
error-pdf-page-out-of-range = la página { $page } no existe
error-pdf-password-protected = el documento está protegido con contraseña; ábrelo y copia sus páginas en su lugar
error-pdf-no-pages = no hay páginas que extraer
error-pdf-crop-outside = el área de recorte está fuera de la página
error-pdf-closed = documento cerrado
error-pdf-saved-unreadable = el documento guardado ya no se abre
error-image-read = no se puede leer el archivo: { $detail }
error-image-invalid = la imagen está dañada o no es válida: { $detail }
error-image-unsupported = las imágenes { $format } aún no son compatibles
error-image-encode = no se puede codificar la imagen: { $detail }
error-exif-malformed = los datos EXIF están mal formados
error-settings-read = no se pueden leer los ajustes: { $detail }
error-settings-invalid = ajustes no válidos: { $detail }
error-remove-location = no se ha podido eliminar la ubicación: { $error }
error-location-unsupported = la información de ubicación se puede eliminar de archivos JPEG, PNG, WebP y TIFF
error-xmp-unsupported = las palabras clave y las descripciones solo se pueden guardar en archivos JPEG, PNG y WebP

## Formats

format-camera-raw = RAW de cámara

## The menu

menu-about = Acerca de Cove
menu-settings = Ajustes…
menu-quit = Salir
menu-file = Archivo
menu-open = Abrir…
menu-clear-recent = Vaciar menú
menu-close = Cerrar ventana
menu-export = Exportar…
menu-share = Compartir
menu-print = Imprimir…
menu-edit = Edición
menu-undo = Deshacer
menu-redo = Rehacer
menu-cut = Cortar
menu-copy = Copiar
menu-paste = Pegar
menu-select-all = Seleccionar todo
menu-find = Buscar
menu-find-next = Buscar siguiente
menu-find-previous = Buscar anterior
menu-view = Ver
menu-hide-sidebar = Ocultar barra lateral
menu-thumbnails = Miniaturas
menu-contents = Tabla de contenido
menu-notes = Resaltados y notas
menu-bookmarks = Marcadores
menu-zoom-in = Ampliar
menu-zoom-out = Reducir
menu-actual-size = Tamaño real
menu-zoom-to-fit = Ajustar a la ventana
menu-inspector = Mostrar inspector
menu-slideshow = Pase de diapositivas
menu-full-screen = Pantalla completa
menu-go = Ir
menu-next-page = Página siguiente
menu-previous-page = Página anterior
menu-go-to-page = Ir a la página…
menu-bookmark = Añadir marcador
menu-tools = Herramientas
menu-markup = Mostrar barra de herramientas de marcación
menu-rotate-left = Girar a la izquierda
menu-rotate-right = Girar a la derecha
menu-crop = Recortar
menu-adjust-color = Ajustar color…
menu-window = Ventana
menu-minimize = Minimizar
menu-zoom = Maximizar

## Outside control

settings-tab-general = General
settings-tab-agents = Agentes
settings-allow-outside-control = Permitir el control externo
settings-allow-outside-control-note = Los agentes de IA pueden leer y cambiar tus archivos en Cove mediante Cove --mcp. Cove pregunta antes de cada agente nuevo.
settings-allowed-agents = Permitidos: { $agents }
settings-forget-agents = Olvidar
agent-prompt-title = ¿Permitir que { $agent } controle Cove?
agent-prompt-body = { $agent } pide usar el control externo de Cove para leer tus archivos abiertos y cambiarlos. Puedes desactivar el control externo en Ajustes.
agent-prompt-allow = Permitir
agent-prompt-deny = No permitir
settings-ask-before-note = Preguntar antes de que un agente:
settings-ask-reading = Lea un archivo
settings-ask-viewing = Cambie la visualización o una ventana
settings-ask-marking-up = Añada marcas a un archivo
agent-ask-read = ¿Permitir que { $agent } lea este archivo?
agent-ask-view = ¿Permitir que { $agent } cambie la visualización?
agent-ask-markup = ¿Permitir que { $agent } añada marcas a este archivo?
agent-ask-body = { $agent } pide usar “{ $tool }”. En Ajustes eliges sobre qué pregunta Cove.

## The assistant

settings-tab-assistant = Asistente
settings-assistant-none = Aún no hay modelos. Añade uno abajo: un modelo local, como los de Ollama, se queda en este equipo; un modelo en la nube necesita una clave de API de su proveedor.
settings-assistant-in-use = En uso
settings-assistant-use = Usar
settings-assistant-remove = Eliminar
settings-assistant-add = Añadir un modelo
settings-assistant-compatible = Servidor compatible con OpenAI
settings-assistant-model = Modelo, como { $example }
settings-assistant-key = Clave de API
settings-assistant-address = Dirección, como { $example }
settings-assistant-context = Contexto
settings-assistant-context-size = { $thousands }K tokens
settings-assistant-context-note = Más contexto permite al asistente leer una parte mayor de un archivo en un chat, pero el modelo ocupa más memoria y puede responder más despacio.
settings-assistant-add-button = Añadir
settings-assistant-use-key = Continuar
settings-assistant-key-where = Crea una clave en el sitio web de { $provider } y pégala aquí.
settings-assistant-get-key = Obtener una clave de API
settings-assistant-key-kept = Tu clave de { $provider } se guarda en el llavero del sistema.
settings-assistant-change-key = Cambiar clave
settings-assistant-key-refused = { $provider } ha rechazado esta clave. Comprueba que se copió entera y desde la cuenta correcta.
settings-assistant-found-at = { $provider } se está ejecutando en { $address }.
settings-assistant-no-server = Cove no ha encontrado { $provider } en ejecución en este equipo. Inícialo o indica su dirección abajo.
settings-assistant-get-server = Obtener { $provider }
settings-assistant-look-again = Buscar de nuevo
settings-assistant-other-address = Usar otra dirección
settings-assistant-looking = Buscando modelos…
settings-assistant-found-none = { $provider } aún no tiene modelos. Descarga uno con él y vuelve a buscar.
settings-assistant-recommended = Recomendado
settings-assistant-uses-tools = Usa herramientas
settings-assistant-sees = Ve imágenes
settings-assistant-no-tools = No puede usar herramientas, que el asistente necesita
settings-assistant-added-tag = Añadido
settings-assistant-trying = Probando…
settings-assistant-fix-it = Abrir la página
settings-assistant-added = { $model } ha respondido y se ha añadido.
settings-assistant-key-needed = Este modelo necesita una clave de API.
settings-assistant-key-failed = No se pudo guardar la clave en el llavero: { $error }
assistant-title = Asistente
assistant-new-chat = Nuevo chat
assistant-ask = Pregunta sobre este archivo
assistant-send = Enviar
assistant-stop = Detener
assistant-thinking = Pensando…
assistant-thoughts = Razonamiento
assistant-running = Ejecutando…
assistant-stopped = Detenido.
assistant-compacting = Resumiendo la parte anterior del chat
assistant-compacted = El chat se estaba haciendo demasiado largo para que { $model } lo lea de una vez, así que se resumió su parte anterior. Puede que el asistente vuelva a leer algunas páginas.
assistant-shortened = El chat era demasiado largo para que { $model } lo lea de una vez, así que se omitieron resultados anteriores de las herramientas. Puede que el asistente vuelva a leer algunas páginas.
assistant-no-model = Primero añade un modelo en Ajustes.
assistant-add-model = El asistente necesita un modelo: un modelo en la nube con su clave de API, o un modelo local.
assistant-open-settings = Añadir un modelo
assistant-switched = Ahora hablas con { $model }.
assistant-add-another = Añadir un modelo…
assistant-group-local = { $provider } en este equipo
assistant-group-remote = { $provider } en { $host }
assistant-problem-context = La conversación ya no cabe en lo que { $model } puede leer de una vez. Empieza un nuevo chat o elige un modelo que pueda leer más.
assistant-problem-key = { $provider } ha rechazado la clave de API. Revísala en Ajustes.
assistant-problem-rate = { $provider } pide ir más despacio. Vuelve a intentarlo en un momento.
assistant-problem-rate-said = { $provider } pide ir más despacio: { $message }
assistant-problem-credit = { $provider } indica que la cuenta no tiene crédito. Una cuenta nueva necesita comprar crédito en el sitio web de { $provider } antes de que su clave funcione; después vuelve a intentarlo.
assistant-problem-model = { $provider } no tiene ningún modelo llamado { $model }. Comprueba su nombre en Ajustes.
assistant-problem-unavailable = { $provider } está ocupado o tiene problemas. Vuelve a intentarlo en un momento.
assistant-problem-unreachable = Cove no ha podido conectar con { $provider }. Comprueba tu conexión o que el servidor esté en ejecución.
assistant-problem-refused = { $model } ha declinado responder.
assistant-problem-other = { $model } no ha respondido: { $message }
pdf-look-up = Consultar «{ $text }» (Google)
pdf-open-link = Abrir enlace
