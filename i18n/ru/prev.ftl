# The English, i18n/en/prev.ftl, says what each message is for. What is missing here shows in English.

## Language

language-name = Русский

## Common

common-cancel = Отменить
common-close = Закрыть
common-save = Сохранить

## Settings

settings-title = Настройки
settings-appearance = Оформление
settings-colors = Цвета
settings-windows = Окна
settings-default-app = Приложение по умолчанию
settings-default-app-label = Открывать файлы в Cove
settings-default-app-note = В Windows приложения по умолчанию выбираются только в её собственных параметрах. Кнопка открывает там страницу Cove.
settings-default-app-status = Типы файлов, открываемые в Cove: { $set } из { $total }.
settings-default-app-button = Сделать по умолчанию
settings-default-app-failed = Не удалось сделать Cove приложением по умолчанию: { $error }
settings-storage = Хранение
settings-version = Cove { $version } ({ $build })

## Markup toolbar

markup-tool-select = Выделение
markup-tool-area = Прямоугольное выделение
markup-tool-highlight = Маркер
markup-tool-note = Заметка
markup-tool-sign = Подписать
markup-tool-redact = Зачернить
markup-apply-redactions = Применить зачернение
markup-shape-style = Стиль фигуры
markup-border-color = Цвет границы
markup-fill-color = Цвет заливки
markup-text-style = Стиль текста
markup-text-bold = Жирный
markup-text-italic = Курсив
markup-text-box-color = Цвет поля
markup-delete = Удалить
markup-undo = Отменить
markup-redo = Повторить

## Markup menus

markup-shape-rectangle = Прямоугольник
markup-shape-rounded-rectangle = Скруглённый прямоугольник
markup-shape-oval = Овал
markup-shape-line = Линия
markup-shape-arrow = Стрелка
markup-shape-star = Звезда
markup-shape-polygon = Многоугольник
markup-shape-speech-bubble = Выноска
markup-shape-loupe = Лупа
markup-shape-mask = Маска
markup-style-highlight = Выделение цветом
markup-style-underline = Подчёркивание
markup-style-strikethrough = Зачёркивание
markup-style-squiggly = Волнистая линия
markup-menu-color = Цвет
markup-menu-font = Шрифт
markup-menu-size = Размер
markup-menu-alignment = Выравнивание
markup-line-width = { $width } пт
markup-dashed = Пунктир

## Notes

markup-kind-note = Заметка
markup-kind-text-box = Текстовое поле
markup-kind-stamp = Штамп
markup-kind-redaction = Зачернение
markup-kind-shape = Фигура
markup-note-done = Готово
markup-note-placeholder = Введите заметку
markup-notes-empty = Нет выделений и заметок
markup-notes-empty-hint = Здесь появятся выделения, заметки и текстовые поля.
markup-notes-page = Страница { $page }

## Markup errors

markup-change-failed = Не удалось изменить документ: { $error }
markup-copy-area-failed = Не удалось скопировать область: { $error }
markup-document-closed = документ закрыт
markup-render-area-failed = не удалось отрисовать область
markup-copy-stopped = копирование прервано

## Signatures

signature-menu-empty = Подписей пока нет.
signature-delete = Удалить подпись
signature-create = Создать подпись…
signature-dialog-title = Создание подписи
signature-tab-draw = Нарисовать
signature-tab-type = Ввести
signature-tab-image = Изображение
signature-draw-hint = Распишитесь на линии мышью, пером или трекпадом.
signature-your-name = Ваше имя
signature-image-hint = Выберите фото или скан своей подписи на белой бумаге.
signature-choose-image = Выбрать изображение…
signature-description = Описание, например «Полное имя» или «Инициалы»
signature-clear = Очистить
signature-ink = Чернила
signature-thickness = Толщина
signature-sign-first = Сначала распишитесь, затем сохраните.
signature-default-name = Подпись { $number }
signature-change-failed = Не удалось изменить подписи: { $error }
signature-removing-stopped = удаление прервано
signature-saving-stopped = сохранение прервано
signature-reading-stopped = чтение прервано
signature-not-an-image = Cove не может прочитать этот файл как изображение
signature-no-frames = в изображении нет кадров
signature-not-found = в изображении не найдена подпись

## Dragging

drag-pages-need-document = Страницы можно перетащить в документ.
drag-image-unsupported = Cove не может открыть это изображение.
drag-area-failed = Не удалось перетащить область: { $error }
drag-pages-failed = Не удалось перетащить страницы: { $error }
drag-start-failed = Не удалось начать перетаскивание.
drag-file-pages = Страницы
drag-file-one-page = { $name } (стр. { $page })
drag-file-page-range = { $name } (стр. { $first }–{ $last })
drag-file-image = Изображение

## PDF window

pdf-opening = Открытие…
pdf-open-failed = Cove не может открыть этот документ
pdf-no-pages = В документе нет страниц.
pdf-document-closed = документ закрыт
pdf-keep-original-failed = не удалось сохранить исходную версию: { $error }
pdf-save-failed = Не удалось сохранить: { $error }
pdf-nothing-to-paste = Нечего вставить.
pdf-pasting-stopped = вставка прервана
pdf-file-dialog-failed = Не удалось показать окно выбора файла: { $error }
pdf-bookmarks-save-failed = Не удалось сохранить закладки: { $error }
pdf-bookmark-page = Страница { $page }
pdf-password-protected = Файл «{ $name }» защищён паролем
pdf-password = Пароль
pdf-password-wrong = Неверный пароль. Попробуйте ещё раз.
pdf-unlock = Разблокировать
pdf-sidebar = Боковая панель
pdf-page-of = из { $count }
pdf-fit-page = По размеру страницы
pdf-fit-width = По ширине
pdf-view-two-pages = Две страницы
pdf-undo = Отменить
pdf-redo = Повторить
pdf-rotate-left = Повернуть влево
pdf-rotate-right = Повернуть вправо
pdf-inspector = Инспектор
pdf-markup = Разметка
pdf-search = Поиск
pdf-searching = Поиск…
pdf-search-match = { $current } из { $total }
pdf-search-match-more = { $current } из { $total }+
pdf-inspector-file = Файл
pdf-inspector-document = Документ
pdf-inspector-pages = Страницы
pdf-inspector-title = Название
pdf-inspector-author = Автор
pdf-inspector-subject = Тема
pdf-inspector-keywords = Ключевые слова
pdf-inspector-created = Создан
pdf-inspector-modified = Изменён
pdf-inspector-application = Приложение
pdf-inspector-producer = Программа создания PDF
pdf-inspector-version = Версия
pdf-inspector-security = Защита
pdf-inspector-not-encrypted = Не зашифрован
pdf-inspector-encrypted = Зашифрован ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } страница
    [few] { $count } страницы
    [many] { $count } страниц
   *[other] { $count } страницы
}
pdf-inspector-page-size = Размер страницы
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } мм ({ $width_in } × { $height_in } дюйм.)
pdf-loading = Загрузка…
pdf-tab-pages = Страницы
pdf-tab-contents = Оглавление
pdf-tab-notes = Выделения и заметки
pdf-tab-bookmarks = Закладки
pdf-no-outline = Нет оглавления
pdf-no-outline-detail = В этом документе нет оглавления.
pdf-no-bookmarks = Нет закладок
pdf-no-bookmarks-detail = Нажмите { $keys }, чтобы добавить закладку.
pdf-no-bookmarks-detail-unbound = Здесь появятся страницы с закладками.
pdf-remove-bookmark = Удалить закладку

## Page editing

pages-insert-blank = Вставить пустую страницу
pages-insert-file = Вставить из файла…
pages-copy = { $count ->
    [1] Скопировать страницу
    [one] Скопировать страницы
    [few] Скопировать страницы
    [many] Скопировать страницы
   *[other] Скопировать страницы
}
pages-paste = { $count ->
    [1] Вставить страницу
    [one] Вставить { $count } страницу
    [few] Вставить { $count } страницы
    [many] Вставить { $count } страниц
   *[other] Вставить { $count } страницы
}
pages-crop = Обрезать по выделению
pages-select-all = Выбрать все страницы
pages-delete = { $count ->
    [1] Удалить страницу
    [one] Удалить страницы
    [few] Удалить страницы
    [many] Удалить страницы
   *[other] Удалить страницы
}
pages-apply-redactions = Применить зачернение…
pages-no-copied = Нет скопированных страниц для вставки.
pages-copied = { $count ->
    [one] Скопирована { $count } страница.
    [few] Скопированы { $count } страницы.
    [many] Скопировано { $count } страниц.
   *[other] Скопировано { $count } страницы.
}
pages-copy-failed = Не удалось скопировать страницы: { $error }
pages-reading-stopped = чтение прервано
pages-read-failed = Не удалось прочитать файл: { $error }
pages-at-least-one = В документе должна быть хотя бы одна страница.
pages-crop-needs-area = Сначала выберите область инструментом прямоугольного выделения.
pages-change-failed = Не удалось изменить страницы: { $error }
pages-no-redactions = Нет зачернений для применения.
pages-redactions-applied = { $count ->
    [one] Применено { $count } зачернение.
    [few] Применено { $count } зачернения.
    [many] Применено { $count } зачернений.
   *[other] Применено { $count } зачернения.
}
pages-forget-versions-failed = Не удалось удалить прежние версии: { $error }
pages-redact-title = Применить зачернение?
pages-redact-body = { $count ->
    [1] Текст, изображения и рисунки под отметкой будут навсегда удалены из документа, а отметка станет чёрным прямоугольником. Это действие нельзя отменить. Прежние версии этого файла, которые хранит Cove, тоже будут удалены.
    [one] Текст, изображения и рисунки под { $count } отметкой будут навсегда удалены из документа, а отметки станут чёрными прямоугольниками. Это действие нельзя отменить. Прежние версии этого файла, которые хранит Cove, тоже будут удалены.
    [few] Текст, изображения и рисунки под { $count } отметками будут навсегда удалены из документа, а отметки станут чёрными прямоугольниками. Это действие нельзя отменить. Прежние версии этого файла, которые хранит Cove, тоже будут удалены.
    [many] Текст, изображения и рисунки под { $count } отметками будут навсегда удалены из документа, а отметки станут чёрными прямоугольниками. Это действие нельзя отменить. Прежние версии этого файла, которые хранит Cove, тоже будут удалены.
   *[other] Текст, изображения и рисунки под { $count } отметками будут навсегда удалены из документа, а отметки станут чёрными прямоугольниками. Это действие нельзя отменить. Прежние версии этого файла, которые хранит Cove, тоже будут удалены.
}
pages-redact-apply = Применить

## PDF export

pages-export-title = Экспорт
pages-export-format = Формат
pages-export-reduce = Уменьшить размер файла (изображения 150 dpi)
pages-export-flatten = Свести аннотации и поля форм
pages-export-flatten-detail = Разметка и заполненные поля станут частью страниц, и изменить их будет нельзя. Неприменённые зачернения не войдут в файл.
pages-export-encrypt = Зашифровать паролем
pages-export-password = Пароль
pages-export-verify-password = Подтверждение пароля
pages-export-resolution = Разрешение
pages-export-dpi = { $dpi } dpi
pages-export-quality = Качество
pages-export-quality-low = Низкое
pages-export-quality-medium = Среднее
pages-export-quality-high = Высокое
pages-export-quality-best = Наилучшее
pages-export-one-file = Все страницы попадут в один файл.
pages-export-file-per-page = Каждая страница сохраняется в отдельный файл с номером после выбранного имени.
pages-export-selected-only = { $count ->
    [1] Только выбранная страница
    [one] Только { $count } выбранная страница
    [few] Только { $count } выбранные страницы
    [many] Только { $count } выбранных страниц
   *[other] Только { $count } выбранной страницы
}
pages-export-choose = Экспортировать…
pages-export-no-password = Введите пароль.
pages-export-password-mismatch = Пароли не совпадают.
pages-export-file-name = { $name } (экспорт)
pages-export-untitled = документ
pages-export-same-file = Экспортируйте в новый файл: этот документ сохраняется сам.
pages-export-exporting = Экспорт «{ $name }»…
pages-export-done = Файл «{ $name }» экспортирован.
pages-export-done-images = Экспортировано изображений: { $count }.
pages-export-failed = Не удалось экспортировать: { $error }
pages-export-stopped = экспорт прерван

## Start window

app-start-open = Открыть…
app-viewer-missing = { $kind }: этот просмотрщик ещё не готов.
app-cannot-open = Cove не может открывать файлы этого типа.
app-cannot-read = Cove не может прочитать этот файл: { $error }
app-kind-pdf = Документ PDF
app-kind-image = Изображение { $format }
app-kind-svg = Рисунок SVG
app-kind-markdown = Документ Markdown
app-file-dialog-failed = Не удалось показать окно выбора файла: { $error }

## Actions

action-open = Открыть
action-settings = Настройки

## Toolbar

app-toolbar-more = Ещё

## File facts

app-fact-name = Имя
app-fact-folder = Папка
app-fact-size = Размер
app-fact-modified = Изменён
app-size-bytes = { $count ->
    [one] { $count } байт
    [few] { $count } байта
    [many] { $count } байт
   *[other] { $count } байта
}
app-size-kb = { $size } КБ
app-size-mb = { $size } МБ
app-size-gb = { $size } ГБ
app-size-tb = { $size } ТБ

## Links and clipboard

app-link-open-failed = Не удалось открыть { $uri }: { $error }
app-copy-no-pixels = в области нет пикселей
app-clipboard-open-failed = Не удалось открыть буфер обмена: { $error }

## Printing

print-failed = Не удалось напечатать: { $error }
print-stopped = Печать прервана
print-no-window = Не удалось напечатать: нет окна для диалога печати
print-dialog-failed = Не удалось показать диалог печати: { $error }
print-job-not-started = принтер не начал задание
print-printer-stopped = принтер остановился

## File dialogs

dialog-open = Открыть
dialog-filter-all = Все поддерживаемые файлы
dialog-filter-pdf = Документы PDF
dialog-filter-images = Изображения
dialog-filter-svg = Рисунки SVG
dialog-filter-markdown = Markdown
dialog-choose-signatures = Выберите папку для подписей
dialog-choose-versions = Выберите папку для истории версий

## Settings, continued

settings-language = Язык
settings-language-system = Как в системе: { $language }
settings-input-language = Язык ввода
settings-input-language-system = По раскладке клавиатуры
settings-input-language-note = Определяет, с какой стороны начинается пустое текстовое поле. Введённый текст сохраняет своё направление.
settings-appearance-system = Как в системе
settings-appearance-light = Светлое
settings-appearance-dark = Тёмное
settings-system-accent-note = Цвета строятся на основе акцентного цвета системы.
settings-accent-chosen-note = Цвета строятся на основе цвета, выбранного ниже.
settings-animations = Анимация
settings-animations-note = Выдвижные панели, плавное движение страниц и мягко появляющиеся меню и окна.
settings-animations-reduced = Отключена, пока в системе включено уменьшение движения.
settings-recent-previews = Показывать миниатюры недавних файлов
settings-recent-previews-note = Маленькое изображение каждого недавнего PDF или картинки в стартовом окне. Если выключено, строки показывают плитку своего типа и недавние файлы не читаются.
settings-storage-signatures = Папка подписей
settings-storage-versions = Папка истории версий
settings-storage-bookmarks = Файл закладок
settings-storage-apply = Применить
settings-storage-choose = Выбрать…
settings-storage-note = Файлы, уже хранящиеся в старом месте, остаются там; перенесите их, чтобы и дальше ими пользоваться. Настройки Cove сохраняются в { $file }.
settings-save-failed = Не удалось сохранить настройки: { $error }
settings-full-path = Укажите полный путь, например C:\Cove.
settings-path-is-folder = { $path } — это папка, а не файл.
settings-folder-missing = Папки { $path } нет. Сначала создайте её или выберите другую.
settings-path-is-file = { $path } — это файл, а не папка.
settings-cannot-write = Cove не может записывать в { $path }: { $error }.

## Export dialog

export-title = Экспорт
export-format = Формат
export-quality = Качество
export-size = Размер
export-choose = Экспортировать…
export-menu-export = Экспортировать…
export-menu-print = Напечатать…
export-format-webp = WebP (без потерь)
export-format-unknown = изображение
export-quality-low = Низкое
export-quality-medium = Среднее
export-quality-high = Высокое
export-quality-best = Наилучшее
export-size-actual = Фактический размер
export-size-scale = { $scale }×
export-size-pixels = { $width } × { $height } пикс.
export-dialog-failed = Не удалось показать окно сохранения: { $error }
export-done = Экспортировано: { $path }
export-failed = Не удалось экспортировать: { $error }
export-stopped = экспорт прерван

## Image window

image-marked-no-edit = Изображения с разметкой нельзя редактировать. Экспортируйте изображение, чтобы сохранить разметку, или удалите её и закройте панель разметки.
image-loading-stopped = загрузка прервана
image-reverting-stopped = возврат версии прерван
image-rendering-stopped = отрисовка прервана
image-saving-stopped = сохранение прервано
image-markup-stopped = разметка прервана
image-no-version-store = Негде хранить версии
image-revert-failed = Не удалось вернуть версию: { $error }
image-read-failed = Не удалось прочитать { $path }: { $error }
image-keep-original-failed = Не удалось сохранить исходную версию: { $error }
image-save-failed = Не удалось сохранить { $path }: { $error }
image-markup-start-failed = Не удалось запустить разметку: { $error }
image-cannot-edit = Анимации и рисунки SVG нельзя редактировать.
image-mark-up-wait = Дождитесь окончания правки, затем размечайте.
image-crop-needs-selection = Сначала выделите область (инструмент «Выделение»), затем обрежьте.
image-size-needed = Введите ширину и высоту в пикселях.
image-cannot-save-format = Изменения в файле «{ $name }» нельзя сохранить в его формате. Используйте экспорт ({ $keys }).
image-cannot-save-format-unbound = Изменения в файле «{ $name }» нельзя сохранить в его формате. Используйте экспорт.
image-cannot-export-animation = Анимации пока нельзя экспортировать.
image-drop-pages = Страницы можно перетащить в документ.
image-drag-failed = Не удалось начать перетаскивание.
image-picture-save-failed = Не удалось сохранить изображение в папку «Загрузки».
image-open-failed = Cove не может открыть это изображение
image-opening = Открытие…
image-name-mismatch-title = Имя не соответствует формату
image-name-mismatch = Файл «{ $name }» будет сохранён в формате { $format }, но его имя оканчивается на .{ $extension }. Другие приложения могут его не открыть.
image-name-mismatch-no-extension = Файл «{ $name }» будет сохранён в формате { $format }, но у его имени нет расширения. Другие приложения могут его не открыть.
image-choose-again = Выбрать снова
image-save-as-is = Сохранить как есть
image-dimensions = { $width } × { $height }
image-frame-position = кадр { $current } из { $total }
image-position = { $current } из { $total }
image-fit = По размеру окна
image-undo = Отменить
image-redo = Повторить
image-inspector = Инспектор
image-adjust-color = Настройка цвета
image-adjust-size = Настройка размера
image-exposure = Экспозиция
image-contrast = Контраст
image-saturation = Насыщенность
image-temperature = Температура
image-tint = Оттенок
image-sepia = Сепия
image-sharpness = Резкость
image-levels = Уровни
image-black-point = Точка чёрного
image-midtones = Средние тона
image-white-point = Точка белого
image-reset-all = Сбросить все
image-current-size = Текущий размер: { $width } × { $height } пикс.
image-width = Ширина
image-height = Высота
image-scale-proportionally = Масштабировать пропорционально
image-resize = Изменить размер
image-inspector-loading = Загрузка…
image-file = Файл
image-format = Формат
image-dimensions-label = Размеры
image-pixels = { $width } × { $height } пикс.
image-no-camera = Нет сведений о камере.
image-location = Местоположение
image-remove-location = Удалить данные о местоположении
image-no-location = Нет сведений о местоположении.
image-keywords-description = Ключевые слова и описание
image-keywords-hint = Ключевые слова через запятую
image-description = Описание
image-keywords-unsupported = Ключевые слова можно сохранить в файлах JPEG, PNG и WebP.
image-revert-to = Вернуть к версии
image-no-versions = Прежних версий нет.
image-revert = Вернуть
image-close-title = Закрыть, не экспортировав разметку?
image-close-body = { $count ->
    [1] Разметка на изображении существует, только пока открыто его окно. Чтобы сохранить её, экспортируйте изображение: разметка будет нарисована на сохранённой копии.
    [one] Разметка на изображениях существует, только пока открыты их окна. Чтобы сохранить её, экспортируйте каждое изображение: разметка будет нарисована на сохранённой копии.
    [few] Разметка на изображениях существует, только пока открыты их окна. Чтобы сохранить её, экспортируйте каждое изображение: разметка будет нарисована на сохранённой копии.
    [many] Разметка на изображениях существует, только пока открыты их окна. Чтобы сохранить её, экспортируйте каждое изображение: разметка будет нарисована на сохранённой копии.
   *[other] Разметка на изображениях существует, только пока открыты их окна. Чтобы сохранить её, экспортируйте каждое изображение: разметка будет нарисована на сохранённой копии.
}
image-close-anyway = Всё равно закрыть

## Markdown

markdown-reading-stopped = чтение прервано
markdown-read-failed = Cove не может прочитать этот файл
markdown-draw-failed = Не удалось отрисовать документ
markdown-export-size = Весь документ, { $width } × { $height } пикс.
markdown-match = { $current } из { $total }
markdown-search = Поиск
markdown-inspector = Инспектор
markdown-file = Файл
markdown-document = Документ
markdown-words = Слова
markdown-lines = Строки
markdown-pictures = Рисунки

## Image details

image-meta-camera = Камера
image-meta-exposure = Экспозиция
image-meta-image = Изображение
image-meta-make = Производитель
image-meta-model = Модель
image-meta-lens = Объектив
image-meta-exposure-time = Выдержка
image-meta-f-number = Диафрагма
image-meta-iso = ISO
image-meta-focal-length = Фокусное расстояние
image-meta-exposure-bias = Экспокоррекция
image-meta-flash = Вспышка
image-meta-date-taken = Дата съёмки
image-meta-orientation = Ориентация
image-meta-color-space = Цветовое пространство
image-meta-software = Программа
image-meta-artist = Автор
image-meta-copyright = Авторские права
image-meta-seconds = { $value } с
image-meta-millimeters = { $value } мм
image-meta-ev = { $value } EV
image-meta-orientation-value = { $value ->
    [1] Обычная
    [2] Отражено по горизонтали
    [3] Повёрнуто на 180°
    [4] Отражено по вертикали
    [5] Отражено по горизонтали, повёрнуто на 90° против часовой стрелки
    [6] Повёрнуто на 90° по часовой стрелке
    [7] Отражено по горизонтали, повёрнуто на 90° по часовой стрелке
    [8] Повёрнуто на 90° против часовой стрелки
   *[other] Неизвестно ({ $value })
}
image-meta-flash-value = { $fired ->
    [yes] Сработала
   *[no] Не сработала
}{ $mode ->
    [on] , принудительно
    [off] , выключена
    [auto] , авто
   *[unknown] {""}
}{ $redeye ->
    [yes] , подавление красных глаз
   *[no] {""}
}
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Без калибровки
   *[other] Другое ({ $code })
}

## Errors

error-pdf-open = не удаётся открыть документ: { $detail }
error-pdf-page-out-of-range = страницы { $page } не существует
error-pdf-password-protected = документ защищён паролем; откройте его и скопируйте страницы оттуда
error-pdf-no-pages = нет страниц для извлечения
error-pdf-crop-outside = область обрезки находится за пределами страницы
error-pdf-closed = документ закрыт
error-pdf-saved-unreadable = сохранённый документ больше не открывается
error-image-read = не удаётся прочитать файл: { $detail }
error-image-invalid = изображение повреждено или недопустимо: { $detail }
error-image-unsupported = изображения { $format } пока не поддерживаются
error-image-encode = не удаётся закодировать изображение: { $detail }
error-exif-malformed = данные EXIF повреждены
error-settings-read = не удаётся прочитать настройки: { $detail }
error-settings-invalid = недопустимые настройки: { $detail }
error-remove-location = не удалось удалить местоположение: { $error }
error-location-unsupported = данные о местоположении можно удалить из файлов JPEG, PNG, WebP и TIFF
error-xmp-unsupported = ключевые слова и описания можно сохранить только в файлах JPEG, PNG и WebP

## Formats

format-camera-raw = RAW камеры

## The menu

menu-about = О программе Cove
menu-settings = Настройки…
menu-quit = Выход
menu-file = Файл
menu-open = Открыть…
menu-clear-recent = Очистить меню
menu-close = Закрыть окно
menu-export = Экспортировать…
menu-share = Поделиться
menu-print = Напечатать…
menu-edit = Правка
menu-undo = Отменить
menu-redo = Повторить
menu-cut = Вырезать
menu-copy = Копировать
menu-paste = Вставить
menu-select-all = Выделить все
menu-find = Найти
menu-find-next = Найти далее
menu-find-previous = Найти ранее
menu-view = Вид
menu-hide-sidebar = Скрыть боковую панель
menu-thumbnails = Миниатюры
menu-contents = Оглавление
menu-notes = Выделения и заметки
menu-bookmarks = Закладки
menu-zoom-in = Увеличить
menu-zoom-out = Уменьшить
menu-actual-size = Фактический размер
menu-zoom-to-fit = По размеру окна
menu-inspector = Показать инспектор
menu-slideshow = Слайд-шоу
menu-full-screen = Полноэкранный режим
menu-go = Переход
menu-next-page = Следующая страница
menu-previous-page = Предыдущая страница
menu-go-to-page = Перейти к странице…
menu-bookmark = Добавить закладку
menu-tools = Инструменты
menu-markup = Показать панель разметки
menu-rotate-left = Повернуть влево
menu-rotate-right = Повернуть вправо
menu-crop = Обрезать
menu-adjust-color = Настроить цвет…
menu-window = Окно
menu-minimize = Свернуть
menu-zoom = Развернуть

## Outside control

settings-tab-general = Общие
settings-tab-agents = Агенты
settings-allow-outside-control = Разрешить внешнее управление
settings-allow-outside-control-note = ИИ-агенты могут читать и изменять ваши файлы в Cove через Cove --mcp. Cove спрашивает перед каждым новым агентом.
settings-allowed-agents = Разрешено: { $agents }
settings-forget-agents = Забыть
agent-prompt-title = Разрешить агенту { $agent } управлять Cove?
agent-prompt-body = { $agent } просит доступ к внешнему управлению Cove, чтобы читать ваши открытые файлы и изменять их. Внешнее управление можно отключить в настройках.
agent-prompt-allow = Разрешить
agent-prompt-deny = Не разрешать
settings-ask-before-note = Спрашивать, прежде чем агент:
settings-ask-reading = Прочитает файл
settings-ask-viewing = Изменит вид или окно
settings-ask-marking-up = Добавит разметку в файл
agent-ask-read = Разрешить агенту { $agent } прочитать этот файл?
agent-ask-view = Разрешить агенту { $agent } изменить вид?
agent-ask-markup = Разрешить агенту { $agent } добавить разметку в этот файл?
agent-ask-body = { $agent } просит использовать «{ $tool }». В настройках можно выбрать, о чём спрашивает Cove.

## The assistant

settings-tab-assistant = Ассистент
settings-assistant-none = Моделей пока нет. Добавьте модель ниже: локальная модель, например в Ollama, остаётся на этом компьютере; облачной модели нужен ключ API от её поставщика.
settings-assistant-in-use = Используется
settings-assistant-use = Использовать
settings-assistant-remove = Удалить
settings-assistant-add = Добавить модель
settings-assistant-compatible = Сервер, совместимый с OpenAI
settings-assistant-model = Модель, например { $example }
settings-assistant-key = Ключ API
settings-assistant-address = Адрес, например { $example }
settings-assistant-context = Контекст
settings-assistant-context-size = { $thousands } тыс. токенов
settings-assistant-context-note = Чем больше контекст, тем большую часть файла ассистент сможет прочитать в одном чате, но модель займёт больше памяти и может отвечать медленнее.
settings-assistant-add-button = Добавить
settings-assistant-use-key = Продолжить
settings-assistant-key-where = Создайте ключ на сайте поставщика { $provider } и вставьте его сюда.
settings-assistant-get-key = Получить ключ API
settings-assistant-key-kept = Ваш ключ для поставщика { $provider } хранится в системной связке ключей.
settings-assistant-change-key = Изменить ключ
settings-assistant-key-refused = Поставщик { $provider } отклонил этот ключ. Проверьте, что он скопирован целиком и из нужной учётной записи.
settings-assistant-found-at = Сервер { $provider } работает по адресу { $address }.
settings-assistant-no-server = На этом компьютере не найден работающий сервер { $provider }. Запустите его или укажите его адрес ниже.
settings-assistant-get-server = Скачать { $provider }
settings-assistant-look-again = Искать снова
settings-assistant-other-address = Использовать другой адрес
settings-assistant-looking = Поиск моделей…
settings-assistant-found-none = На сервере { $provider } пока нет моделей. Скачайте модель с его помощью и поищите снова.
settings-assistant-recommended = Рекомендуется
settings-assistant-uses-tools = Использует инструменты
settings-assistant-sees = Видит изображения
settings-assistant-no-tools = Не умеет использовать инструменты, нужные ассистенту
settings-assistant-added-tag = Добавлена
settings-assistant-trying = Проверка…
settings-assistant-fix-it = Открыть страницу
settings-assistant-added = Модель { $model } ответила и добавлена.
settings-assistant-key-needed = Этой модели нужен ключ API.
settings-assistant-key-failed = Не удалось сохранить ключ в связке ключей: { $error }
assistant-title = Ассистент
assistant-new-chat = Новый чат
assistant-ask = Спросите об этом файле
assistant-send = Отправить
assistant-stop = Остановить
assistant-thinking = Думает…
assistant-thoughts = Размышления
assistant-running = Выполняется…
assistant-stopped = Остановлено.
assistant-compacting = Подводится итог начала чата
assistant-compacted = Чат становился слишком длинным, чтобы { $model } мог прочитать его целиком, поэтому его начало было кратко изложено. Помощник может перечитать некоторые страницы.
assistant-shortened = Чат был слишком длинным, чтобы { $model } мог прочитать его целиком, поэтому прежние результаты инструментов опущены. Помощник может перечитать некоторые страницы.
assistant-no-model = Сначала добавьте модель в настройках.
assistant-add-model = Ассистенту нужна модель: облачная модель с ключом API или локальная модель.
assistant-open-settings = Добавить модель
assistant-switched = Теперь вы общаетесь с моделью { $model }.
assistant-add-another = Добавить модель…
assistant-group-local = { $provider } на этом компьютере
assistant-group-remote = { $provider } по адресу { $host }
assistant-problem-context = Разговор больше не помещается в объём, который модель { $model } может прочитать за раз. Начните новый чат или выберите модель, которая читает больше.
assistant-problem-key = Поставщик { $provider } отклонил ключ API. Проверьте его в настройках.
assistant-problem-rate = Поставщик { $provider } просит снизить частоту запросов. Повторите попытку чуть позже.
assistant-problem-rate-said = Поставщик { $provider } просит снизить частоту запросов: { $message }
assistant-problem-credit = Поставщик { $provider } сообщает, что на балансе учётной записи нет средств. Для новой учётной записи сначала нужно пополнить баланс на сайте поставщика { $provider }, только тогда ключ заработает; затем повторите попытку.
assistant-problem-model = У поставщика { $provider } нет модели с именем { $model }. Проверьте её имя в настройках.
assistant-problem-unavailable = Поставщик { $provider } перегружен или испытывает проблемы. Повторите попытку чуть позже.
assistant-problem-unreachable = Cove не удалось связаться с поставщиком { $provider }. Проверьте подключение или работает ли сервер.
assistant-problem-refused = Модель { $model } отказалась отвечать.
assistant-problem-other = Модель { $model } не ответила: { $message }
pdf-look-up = Найти «{ $text }» в словаре (Google)
pdf-open-link = Открыть ссылку
