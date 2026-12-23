# The English, i18n/en/prev.ftl, says what each message is for. What is missing here shows in English.

## Language

language-name = 繁體中文

## Common

common-cancel = 取消
common-close = 關閉
common-save = 儲存

## Settings

settings-title = 設定
settings-appearance = 外觀
settings-colors = 顏色
settings-windows = 視窗
settings-default-app = 預設 App
settings-default-app-label = 使用 Cove 開啟檔案
settings-default-app-note = Windows 只允許在其自身的「設定」中選擇預設 App。此按鈕會在那裡開啟 Cove 的頁面。
settings-default-app-status = { $total } 種檔案類型中有 { $set } 種使用 Cove 開啟。
settings-default-app-button = 設為預設
settings-default-app-failed = 無法將 Cove 設為預設：{ $error }
settings-storage = 儲存位置
settings-version = Cove { $version }（{ $build }）

## Markup toolbar

markup-tool-select = 選取
markup-tool-area = 矩形選取
markup-tool-highlight = 標示重點
markup-tool-note = 附註
markup-tool-sign = 簽名
markup-tool-redact = 塗黑
markup-apply-redactions = 套用塗黑
markup-shape-style = 形狀樣式
markup-border-color = 邊框顏色
markup-fill-color = 填滿顏色
markup-text-style = 文字樣式
markup-text-bold = 粗體
markup-text-italic = 斜體
markup-text-box-color = 文字方塊顏色
markup-delete = 刪除
markup-undo = 還原
markup-redo = 重做

## Markup menus

markup-shape-rectangle = 矩形
markup-shape-rounded-rectangle = 圓角矩形
markup-shape-oval = 橢圓形
markup-shape-line = 線條
markup-shape-arrow = 箭頭
markup-shape-star = 星形
markup-shape-polygon = 多邊形
markup-shape-speech-bubble = 對話泡泡
markup-shape-loupe = 放大鏡
markup-shape-mask = 遮罩
markup-style-highlight = 標示重點
markup-style-underline = 底線
markup-style-strikethrough = 刪除線
markup-style-squiggly = 波浪線
markup-menu-color = 顏色
markup-menu-font = 字體
markup-menu-size = 大小
markup-menu-alignment = 對齊
markup-line-width = { $width } pt
markup-dashed = 虛線

## Notes

markup-kind-note = 附註
markup-kind-text-box = 文字框
markup-kind-stamp = 圖章
markup-kind-redaction = 塗黑
markup-kind-shape = 形狀
markup-note-done = 完成
markup-note-placeholder = 輸入附註
markup-notes-empty = 沒有重點標示或附註
markup-notes-empty-hint = 重點標示、附註和文字框會顯示在這裡。
markup-notes-page = 第 { $page } 頁

## Markup errors

markup-change-failed = 無法更改文件：{ $error }
markup-copy-area-failed = 無法複製該區域：{ $error }
markup-document-closed = 文件已關閉
markup-render-area-failed = 無法繪製該區域
markup-copy-stopped = 複製已中斷

## Signatures

signature-menu-empty = 尚無簽名。
signature-delete = 刪除簽名
signature-create = 製作簽名…
signature-dialog-title = 製作簽名
signature-tab-draw = 手寫
signature-tab-type = 鍵入
signature-tab-image = 影像
signature-draw-hint = 使用滑鼠、觸控筆或觸控板在線上簽名。
signature-your-name = 你的姓名
signature-image-hint = 選擇一張寫在白紙上的簽名照片或掃描檔。
signature-choose-image = 選擇影像…
signature-description = 描述，例如全名或姓名縮寫
signature-clear = 清除
signature-ink = 墨水
signature-thickness = 粗細
signature-sign-first = 請先簽名，再儲存。
signature-default-name = 簽名 { $number }
signature-change-failed = 無法更改簽名：{ $error }
signature-removing-stopped = 移除已中斷
signature-saving-stopped = 儲存已中斷
signature-reading-stopped = 讀取已中斷
signature-not-an-image = 該檔案不是 Cove 可讀取的影像
signature-no-frames = 該影像沒有影格
signature-not-found = 影像中找不到簽名

## Dragging

drag-pages-need-document = 頁面可以拖放到文件上。
drag-image-unsupported = Cove 無法開啟此影像。
drag-area-failed = 無法拖移該區域：{ $error }
drag-pages-failed = 無法拖移頁面：{ $error }
drag-start-failed = 無法開始拖移。
drag-file-pages = 頁面
drag-file-one-page = { $name }（第 { $page } 頁）
drag-file-page-range = { $name }（第 { $first }–{ $last } 頁）
drag-file-image = 影像

## PDF window

pdf-opening = 正在開啟…
pdf-open-failed = Cove 無法開啟此文件
pdf-no-pages = 此文件沒有頁面。
pdf-document-closed = 文件已關閉
pdf-keep-original-failed = 無法保留原始版本：{ $error }
pdf-save-failed = 無法儲存：{ $error }
pdf-nothing-to-paste = 沒有可貼上的內容。
pdf-pasting-stopped = 貼上已中斷
pdf-file-dialog-failed = 無法顯示檔案對話框：{ $error }
pdf-bookmarks-save-failed = 無法儲存書籤：{ $error }
pdf-bookmark-page = 第 { $page } 頁
pdf-password-protected = 「{ $name }」受密碼保護
pdf-password = 密碼
pdf-password-wrong = 密碼不正確，請再試一次。
pdf-unlock = 解鎖
pdf-sidebar = 側邊欄
pdf-page-of = / { $count }
pdf-fit-page = 符合頁面
pdf-fit-width = 符合寬度
pdf-view-two-pages = 雙頁
pdf-undo = 還原
pdf-redo = 重做
pdf-rotate-left = 向左旋轉
pdf-rotate-right = 向右旋轉
pdf-inspector = 檢閱器
pdf-markup = 標示
pdf-search = 搜尋
pdf-searching = 正在搜尋…
pdf-search-match = { $current } / { $total }
pdf-search-match-more = { $current } / { $total }+
pdf-inspector-file = 檔案
pdf-inspector-document = 文件
pdf-inspector-pages = 頁面
pdf-inspector-title = 標題
pdf-inspector-author = 作者
pdf-inspector-subject = 主旨
pdf-inspector-keywords = 關鍵字
pdf-inspector-created = 建立日期
pdf-inspector-modified = 修改日期
pdf-inspector-application = 應用程式
pdf-inspector-producer = PDF 製作程式
pdf-inspector-version = 版本
pdf-inspector-security = 安全性
pdf-inspector-not-encrypted = 未加密
pdf-inspector-encrypted = 已加密（{ $method }）
pdf-inspector-page-count = { $count } 頁
pdf-inspector-page-size = 頁面大小
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm（{ $width_in } × { $height_in } in）
pdf-loading = 正在載入…
pdf-tab-pages = 頁面
pdf-tab-contents = 目錄
pdf-tab-notes = 重點標示與附註
pdf-tab-bookmarks = 書籤
pdf-no-outline = 沒有目錄
pdf-no-outline-detail = 此文件沒有大綱。
pdf-no-bookmarks = 沒有書籤
pdf-no-bookmarks-detail = 按下 { $keys } 即可將頁面加入書籤。
pdf-no-bookmarks-detail-unbound = 加入書籤的頁面會顯示在這裡。
pdf-remove-bookmark = 移除書籤

## Page editing

pages-insert-blank = 插入空白頁面
pages-insert-file = 從檔案插入…
pages-copy = 複製頁面
pages-paste = 貼上 { $count } 個頁面
pages-crop = 裁切為選取範圍
pages-select-all = 選取所有頁面
pages-delete = 刪除頁面
pages-apply-redactions = 套用塗黑…
pages-no-copied = 沒有可貼上的已複製頁面。
pages-copied = 已複製 { $count } 個頁面。
pages-copy-failed = 無法複製頁面：{ $error }
pages-reading-stopped = 讀取已中斷
pages-read-failed = 無法讀取檔案：{ $error }
pages-at-least-one = 文件至少需要一個頁面。
pages-crop-needs-area = 請先使用矩形選取工具選取一個區域。
pages-change-failed = 無法更改頁面：{ $error }
pages-no-redactions = 沒有可套用的塗黑。
pages-redactions-applied = 已套用 { $count } 處塗黑。
pages-forget-versions-failed = 無法刪除先前的版本：{ $error }
pages-redact-title = 要套用塗黑嗎？
pages-redact-body = { $count } 處標記下的文字、影像和繪圖將從文件中永久移除，標記會變成黑色方塊。此動作無法還原，而且 Cove 保留的此檔案先前版本也會被刪除。
pages-redact-apply = 套用

## PDF export

pages-export-title = 輸出
pages-export-format = 格式
pages-export-reduce = 縮減檔案大小（影像為 150 dpi）
pages-export-flatten = 平面化註解和表單欄位
pages-export-flatten-detail = 標示和已填寫的欄位會成為頁面的一部分，無法再編輯。尚未套用的塗黑標記將不會包含在內。
pages-export-encrypt = 使用密碼加密
pages-export-password = 密碼
pages-export-verify-password = 確認密碼
pages-export-resolution = 解析度
pages-export-dpi = { $dpi } dpi
pages-export-quality = 品質
pages-export-quality-low = 低
pages-export-quality-medium = 中
pages-export-quality-high = 高
pages-export-quality-best = 最佳
pages-export-one-file = 所有頁面會輸出成一個檔案。
pages-export-file-per-page = 每個頁面會儲存為獨立的檔案，並在你選擇的名稱後加上編號。
pages-export-selected-only = 僅所選的 { $count } 頁
pages-export-choose = 輸出…
pages-export-no-password = 請輸入密碼。
pages-export-password-mismatch = 密碼不相符。
pages-export-file-name = { $name }（已輸出）
pages-export-untitled = 文件
pages-export-same-file = 請輸出至新檔案；此文件會自動儲存。
pages-export-exporting = 正在輸出「{ $name }」…
pages-export-done = 已輸出「{ $name }」。
pages-export-done-images = 已輸出 { $count } 張影像。
pages-export-failed = 無法輸出：{ $error }
pages-export-stopped = 輸出已中斷

## Start window

app-start-open = 開啟…
app-viewer-missing = { $kind }：此檢視器尚未完成。
app-cannot-open = Cove 無法開啟此類檔案。
app-cannot-read = Cove 無法讀取此檔案：{ $error }
app-kind-pdf = PDF 文件
app-kind-image = { $format } 影像
app-kind-svg = SVG 繪圖
app-kind-markdown = Markdown 文件
app-file-dialog-failed = 無法顯示檔案對話框：{ $error }

## Actions

action-open = 開啟
action-settings = 設定

## Toolbar

app-toolbar-more = 更多

## File facts

app-fact-name = 名稱
app-fact-folder = 資料夾
app-fact-size = 大小
app-fact-modified = 修改日期
app-size-bytes = { $count } 位元組
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-open-failed = 無法開啟 { $uri }：{ $error }
app-copy-no-pixels = 該區域沒有像素
app-clipboard-open-failed = 無法開啟剪貼簿：{ $error }

## Printing

print-failed = 無法列印：{ $error }
print-stopped = 列印已中斷
print-no-window = 無法列印：沒有可顯示列印對話框的視窗
print-dialog-failed = 無法顯示列印對話框：{ $error }
print-job-not-started = 印表機未開始列印工作
print-printer-stopped = 印表機已停止

## File dialogs

dialog-open = 開啟
dialog-filter-all = 所有支援的檔案
dialog-filter-pdf = PDF 文件
dialog-filter-images = 影像
dialog-filter-svg = SVG 繪圖
dialog-filter-markdown = Markdown
dialog-choose-signatures = 選擇簽名資料夾
dialog-choose-versions = 選擇版本記錄資料夾

## Settings, continued

settings-language = 語言
settings-language-system = 系統預設：{ $language }
settings-input-language = 輸入語言
settings-input-language-system = 依照鍵盤配置
settings-input-language-note = 決定空白文字欄位從哪一側開始。你輸入的文字會保有其本身的方向。
settings-appearance-system = 系統
settings-appearance-light = 淺色
settings-appearance-dark = 深色
settings-system-accent-note = 顏色是根據系統的強調色產生。
settings-accent-chosen-note = 顏色是根據下方選擇的顏色產生。
settings-animations = 動畫
settings-animations-note = 滑動的列、面板和頁面，以及柔和淡入淡出的選單和對話框。
settings-animations-reduced = 系統要求減少動態效果時會關閉。
settings-recent-previews = 顯示最近檔案的預覽
settings-recent-previews-note = 在開始視窗中為每個最近的 PDF 或影像顯示一張小圖。關閉時，各列只顯示其類型的圖塊，不讀取任何最近檔案。
settings-storage-signatures = 簽名資料夾
settings-storage-versions = 版本記錄資料夾
settings-storage-bookmarks = 書籤檔案
settings-storage-apply = 套用
settings-storage-choose = 選擇…
settings-storage-note = 已存放在舊位置的檔案會留在原處；若要繼續使用，請將它們搬移過去。Cove 的 App 設定儲存在 { $file }。
settings-save-failed = 無法儲存設定：{ $error }
settings-full-path = 請使用完整路徑，例如 C:\Cove。
settings-path-is-folder = { $path } 是資料夾，不是檔案。
settings-folder-missing = 資料夾 { $path } 不存在。請先建立它，或選擇一個資料夾。
settings-path-is-file = { $path } 是檔案，不是資料夾。
settings-cannot-write = Cove 無法寫入 { $path }：{ $error }。

## Export dialog

export-title = 輸出
export-format = 格式
export-quality = 品質
export-size = 大小
export-choose = 輸出…
export-menu-export = 輸出…
export-menu-print = 列印…
export-format-webp = WebP（無損）
export-format-unknown = 影像
export-quality-low = 低
export-quality-medium = 中
export-quality-high = 高
export-quality-best = 最佳
export-size-actual = 實際大小
export-size-scale = { $scale }×
export-size-pixels = { $width } × { $height } 像素
export-dialog-failed = 無法顯示儲存對話框：{ $error }
export-done = 已輸出 { $path }
export-failed = 無法輸出：{ $error }
export-stopped = 輸出已中斷

## Image window

image-marked-no-edit = 含有標示的影像無法編輯。請輸出以保留標示，或刪除標示並關閉標示列。
image-loading-stopped = 載入已中斷
image-reverting-stopped = 回復已中斷
image-rendering-stopped = 繪製已中斷
image-saving-stopped = 儲存已中斷
image-markup-stopped = 標示已中斷
image-no-version-store = 沒有可保留版本的位置
image-revert-failed = 無法回復：{ $error }
image-read-failed = 無法讀取 { $path }：{ $error }
image-keep-original-failed = 無法保留原始版本：{ $error }
image-save-failed = 無法儲存 { $path }：{ $error }
image-markup-start-failed = 無法開始標示：{ $error }
image-cannot-edit = 動畫和 SVG 繪圖無法編輯。
image-mark-up-wait = 請等編輯完成後再加上標示。
image-crop-needs-selection = 請先拖出一個選取範圍（選取工具），再進行裁切。
image-size-needed = 請輸入以像素為單位的寬度和高度。
image-cannot-save-format = 對「{ $name }」的更改無法以其格式儲存。請使用輸出（{ $keys }）。
image-cannot-save-format-unbound = 對「{ $name }」的更改無法以其格式儲存。請使用輸出。
image-cannot-export-animation = 目前尚無法輸出動畫。
image-drop-pages = 頁面可以拖放到文件上。
image-drag-failed = 無法開始拖移。
image-picture-save-failed = 無法將影像儲存到「下載」資料夾。
image-open-failed = Cove 無法開啟此影像
image-opening = 正在開啟…
image-name-mismatch-title = 名稱與格式不符
image-name-mismatch = 「{ $name }」將儲存為 { $format } 檔案，但其名稱結尾為 .{ $extension }。其他 App 可能無法開啟。
image-name-mismatch-no-extension = 「{ $name }」將儲存為 { $format } 檔案，但其名稱沒有副檔名。其他 App 可能無法開啟。
image-choose-again = 重新選擇
image-save-as-is = 照原樣儲存
image-dimensions = { $width } × { $height }
image-frame-position = 影格 { $current } / { $total }
image-position = { $current } / { $total }
image-fit = 符合視窗
image-undo = 還原
image-redo = 重做
image-inspector = 檢閱器
image-adjust-color = 調整顏色
image-adjust-size = 調整大小
image-exposure = 曝光
image-contrast = 對比
image-saturation = 飽和度
image-temperature = 色溫
image-tint = 色調
image-sepia = 棕褐色
image-sharpness = 銳利度
image-levels = 色階
image-black-point = 黑點
image-midtones = 中間調
image-white-point = 白點
image-reset-all = 全部重置
image-current-size = 目前大小：{ $width } × { $height } 像素
image-width = 寬度
image-height = 高度
image-scale-proportionally = 等比例縮放
image-resize = 調整大小
image-inspector-loading = 正在載入…
image-file = 檔案
image-format = 格式
image-dimensions-label = 尺寸
image-pixels = { $width } × { $height } 像素
image-no-camera = 沒有相機資訊。
image-location = 位置
image-remove-location = 移除位置資訊
image-no-location = 沒有位置資訊。
image-keywords-description = 關鍵字與描述
image-keywords-hint = 關鍵字，以逗號分隔
image-description = 描述
image-keywords-unsupported = 關鍵字可儲存在 JPEG、PNG 和 WebP 檔案中。
image-revert-to = 回復成
image-no-versions = 沒有先前的版本。
image-revert = 回復
image-close-title = 要關閉而不輸出標示嗎？
image-close-body = 影像上的標示只會在其視窗開啟期間保留。若要保留標示，請輸出影像：標示會繪製到你儲存的副本中。
image-close-anyway = 仍要關閉

## Markdown

markdown-reading-stopped = 讀取已中斷
markdown-read-failed = Cove 無法讀取此檔案
markdown-draw-failed = 無法繪製文件
markdown-export-size = 整份文件，{ $width } × { $height } 像素
markdown-match = { $current } / { $total }
markdown-search = 搜尋
markdown-inspector = 檢閱器
markdown-file = 檔案
markdown-document = 文件
markdown-words = 字數
markdown-lines = 行數
markdown-pictures = 圖片

## Image details

image-meta-camera = 相機
image-meta-exposure = 曝光
image-meta-image = 影像
image-meta-make = 製造商
image-meta-model = 型號
image-meta-lens = 鏡頭
image-meta-exposure-time = 曝光時間
image-meta-f-number = 光圈值
image-meta-iso = ISO
image-meta-focal-length = 焦距
image-meta-exposure-bias = 曝光補償
image-meta-flash = 閃光燈
image-meta-date-taken = 拍攝日期
image-meta-orientation = 方向
image-meta-color-space = 色彩空間
image-meta-software = 軟體
image-meta-artist = 作者
image-meta-copyright = 版權
image-meta-seconds = { $value } s
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
image-meta-orientation-value = { $value ->
    [1] 正常
    [2] 水平鏡像
    [3] 旋轉 180°
    [4] 垂直鏡像
    [5] 水平鏡像，逆時針旋轉 90°
    [6] 順時針旋轉 90°
    [7] 水平鏡像，順時針旋轉 90°
    [8] 逆時針旋轉 90°
   *[other] 未知（{ $value }）
}
image-meta-flash-value = { $fired ->
    [yes] 已閃光
   *[no] 未閃光
}{ $mode ->
    [on] ，強制閃光
    [off] ，關閉
    [auto] ，自動
   *[unknown] {""}
}{ $redeye ->
    [yes] ，防紅眼
   *[no] {""}
}
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] 未校準
   *[other] 其他（{ $code }）
}

## Errors

error-pdf-open = 無法開啟文件：{ $detail }
error-pdf-page-out-of-range = 第 { $page } 頁不存在
error-pdf-password-protected = 文件受密碼保護；請先開啟文件，再複製其頁面
error-pdf-no-pages = 沒有可擷取的頁面
error-pdf-crop-outside = 裁切區域位於頁面之外
error-pdf-closed = 文件已關閉
error-pdf-saved-unreadable = 儲存的文件已無法開啟
error-image-read = 無法讀取檔案：{ $detail }
error-image-invalid = 影像已損毀或無效：{ $detail }
error-image-unsupported = 尚不支援 { $format } 影像
error-image-encode = 無法編碼影像：{ $detail }
error-exif-malformed = EXIF 資料格式錯誤
error-settings-read = 無法讀取設定：{ $detail }
error-settings-invalid = 設定無效：{ $detail }
error-remove-location = 無法移除位置：{ $error }
error-location-unsupported = 只能從 JPEG、PNG、WebP 和 TIFF 檔案移除位置資訊
error-xmp-unsupported = 關鍵字和描述只能儲存在 JPEG、PNG 和 WebP 檔案中

## Formats

format-camera-raw = 相機 RAW

## The menu

menu-about = 關於 Cove
menu-settings = 設定…
menu-quit = 結束
menu-file = 檔案
menu-open = 打開…
menu-clear-recent = 清除選單
menu-close = 關閉視窗
menu-export = 輸出…
menu-share = 分享
menu-print = 列印…
menu-edit = 編輯
menu-undo = 復原
menu-redo = 重做
menu-cut = 剪下
menu-copy = 複製
menu-paste = 貼上
menu-select-all = 全選
menu-find = 尋找
menu-find-next = 尋找下一個
menu-find-previous = 尋找上一個
menu-view = 檢視
menu-hide-sidebar = 隱藏側邊欄
menu-thumbnails = 縮覽圖
menu-contents = 目錄
menu-notes = 重點標示與附註
menu-bookmarks = 書籤
menu-zoom-in = 放大
menu-zoom-out = 縮小
menu-actual-size = 實際大小
menu-zoom-to-fit = 縮放至符合大小
menu-inspector = 顯示檢閱器
menu-slideshow = 幻燈片秀
menu-full-screen = 全螢幕
menu-go = 前往
menu-next-page = 下一頁
menu-previous-page = 上一頁
menu-go-to-page = 前往頁面…
menu-bookmark = 加入書籤
menu-tools = 工具
menu-markup = 顯示標示工具列
menu-rotate-left = 向左旋轉
menu-rotate-right = 向右旋轉
menu-crop = 裁切
menu-adjust-color = 調整顏色…
menu-window = 視窗
menu-minimize = 最小化
menu-zoom = 放到最大

## Outside control

settings-tab-general = 一般
settings-tab-agents = 代理程式
settings-allow-outside-control = 允許外部控制
settings-allow-outside-control-note = AI 代理程式可以透過 Cove --mcp 讀取和變更你在 Cove 中的檔案。每個新的代理程式接入前，Cove 都會先詢問。
settings-allowed-agents = 已允許：{ $agents }
settings-forget-agents = 忘記
agent-prompt-title = 要允許 { $agent } 控制 Cove 嗎？
agent-prompt-body = { $agent } 要求使用 Cove 的外部控制，以讀取和變更你開啟的檔案。你可以在「設定」中關閉外部控制。
agent-prompt-allow = 允許
agent-prompt-deny = 不允許
settings-ask-before-note = 代理程式執行以下操作前先詢問：
settings-ask-reading = 讀取檔案
settings-ask-viewing = 變更顯示方式或視窗
settings-ask-marking-up = 為檔案加上標示
agent-ask-read = 要允許 { $agent } 讀取這個檔案嗎？
agent-ask-view = 要允許 { $agent } 變更顯示方式嗎？
agent-ask-markup = 要允許 { $agent } 為這個檔案加上標示嗎？
agent-ask-body = { $agent } 要求使用「{ $tool }」。你可以在「設定」中選擇 Cove 要詢問哪些操作。

## The assistant

settings-tab-assistant = 助理
settings-assistant-none = 尚未有模型。請在下方加入：本機模型（例如 Ollama 的模型）只在這部電腦上執行；雲端模型需要其供應商的 API 金鑰。
settings-assistant-in-use = 使用中
settings-assistant-use = 使用
settings-assistant-remove = 移除
settings-assistant-add = 加入模型
settings-assistant-compatible = 與 OpenAI 相容的伺服器
settings-assistant-model = 模型，例如 { $example }
settings-assistant-key = API 金鑰
settings-assistant-address = 位址，例如 { $example }
settings-assistant-context = 上下文
settings-assistant-context-size = { $thousands }K Token
settings-assistant-context-note = 調大後，助理在一次對話中可以讀取檔案的更多內容，但模型會占用更多記憶體，回答也可能變慢。
settings-assistant-add-button = 加入
settings-assistant-use-key = 繼續
settings-assistant-key-where = 在 { $provider } 的網站上建立金鑰，然後貼到這裡。
settings-assistant-get-key = 取得 API 金鑰
settings-assistant-key-kept = 你的 { $provider } 金鑰保存在系統鑰匙圈中。
settings-assistant-change-key = 更改金鑰
settings-assistant-key-refused = { $provider } 拒絕了這個金鑰。請檢查是否從正確的帳號完整複製了金鑰。
settings-assistant-found-at = { $provider } 正在 { $address } 執行。
settings-assistant-no-server = Cove 在這部電腦上找不到正在執行的 { $provider }。請啟動它，或在下方輸入它的位址。
settings-assistant-get-server = 取得 { $provider }
settings-assistant-look-again = 重新尋找
settings-assistant-other-address = 使用其他位址
settings-assistant-looking = 正在尋找模型…
settings-assistant-found-none = { $provider } 尚未有模型。請先用它下載模型，然後重新尋找。
settings-assistant-recommended = 推薦
settings-assistant-uses-tools = 可使用工具
settings-assistant-sees = 可辨識圖片
settings-assistant-no-tools = 無法使用工具，而助理需要工具
settings-assistant-added-tag = 已加入
settings-assistant-trying = 正在嘗試…
settings-assistant-fix-it = 開啟頁面
settings-assistant-added = { $model } 已回應，已加入。
settings-assistant-key-needed = 這個模型需要 API 金鑰。
settings-assistant-key-failed = 無法將金鑰保存到鑰匙圈：{ $error }
assistant-title = 助理
assistant-new-chat = 新對話
assistant-ask = 詢問有關這個檔案的問題
assistant-send = 傳送
assistant-stop = 停止
assistant-thinking = 正在思考…
assistant-thoughts = 思考過程
assistant-running = 正在執行…
assistant-stopped = 已停止。
assistant-compacting = 正在摘要先前的對話
assistant-compacted = 對話越來越長，{ $model } 無法一次讀完，因此已將先前的部分做成摘要。助理可能會重新閱讀部分頁面。
assistant-shortened = 對話太長，{ $model } 無法一次讀完，因此省略了先前的工具結果。助理可能會重新閱讀部分頁面。
assistant-no-model = 請先在「設定」中加入模型。
assistant-add-model = 助理需要一個模型：附有 API 金鑰的雲端模型，或本機模型。
assistant-open-settings = 加入模型
assistant-switched = 現在使用 { $model } 對話。
assistant-add-another = 加入模型…
assistant-group-local = 這部電腦上的 { $provider }
assistant-group-remote = { $host } 上的 { $provider }
assistant-problem-context = 對話內容已超出 { $model } 一次能讀取的範圍。請開始新對話，或選擇能讀取更多內容的模型。
assistant-problem-key = { $provider } 拒絕了 API 金鑰。請在「設定」中檢查。
assistant-problem-rate = { $provider } 要求降低請求頻率。請稍後再試。
assistant-problem-rate-said = { $provider } 要求降低請求頻率：{ $message }
assistant-problem-credit = { $provider } 表示帳號沒有餘額。新帳號需要先在 { $provider } 的網站上購買額度，金鑰才能使用；購買後請再試一次。
assistant-problem-model = { $provider } 沒有名為 { $model } 的模型。請在「設定」中檢查名稱。
assistant-problem-unavailable = { $provider } 忙碌中或發生問題。請稍後再試。
assistant-problem-unreachable = Cove 無法連線到 { $provider }。請檢查網路連線，或確認伺服器正在執行。
assistant-problem-refused = { $model } 拒絕回答。
assistant-problem-other = { $model } 未回答：{ $message }
pdf-look-up = 查詢「{ $text }」 (Google)
pdf-open-link = 打開連結
