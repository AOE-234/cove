use super::*;

/// The named system services this Mac offers, each with its identifier in
/// `share-order` / `share-hidden`, in their preferred menu order.
pub(super) fn preferred_services() -> Vec<(&'static str, Retained<NSSharingService>)> {
    // SAFETY: these AppKit constants are available since macOS 10.8.
    unsafe {
        [
            ("airdrop", NSSharingServiceNameSendViaAirDrop),
            ("mail", NSSharingServiceNameComposeEmail),
            ("messages", NSSharingServiceNameComposeMessage),
        ]
    }
    .into_iter()
    .filter_map(|(id, name)| Some((id, NSSharingService::sharingServiceNamed(name)?)))
    .collect()
}

/// A single local file URL is the complete payload for discovery and delivery.
pub(super) fn attachment(url: &NSURL) -> Retained<NSArray> {
    NSArray::from_slice(&[url])
}

/// Stable identifier for a system sharing service in `share-order` / `share-hidden`.
pub fn service_id(service: &NSSharingService) -> String {
    preferred_services()
        .into_iter()
        .find(|(_, known)| **known == *service)
        .map_or_else(
            || format!("service:{}", service.title()),
            |(id, _)| id.to_owned(),
        )
}

/// Stable identifier for a user-added app in `share-order` / `share-hidden`.
pub fn app_id(path: &Path) -> String {
    format!("app:{}", path.display())
}

/// One row shown inside the inline Share Menu Customizer sheet.
#[derive(Debug, Clone)]
pub struct ShareEntry {
    pub id: String,
    pub label: String,
    pub sf_symbol: Option<&'static str>,
    pub app_path: Option<PathBuf>,
    pub kind: Option<AppKind>,
    pub present: bool,
}

/// Builds the ordered list of Share targets (built-in macOS services plus
/// user-added apps) for the inline Share Customizer sheet.
pub fn customizer_entries(apps: &[PathBuf], order: &[String]) -> Vec<ShareEntry> {
    let mut entries: Vec<ShareEntry> = [
        ("airdrop", "AirDrop", "airplayaudio"),
        ("mail", "Mail", "envelope"),
        ("messages", "Messages", "message"),
    ]
    .into_iter()
    .map(|(id, label, symbol)| ShareEntry {
        id: id.to_owned(),
        label: label.to_owned(),
        sf_symbol: Some(symbol),
        app_path: None,
        kind: None,
        present: true,
    })
    .collect();
    for path in apps {
        let kind = app_kind(path);
        entries.push(ShareEntry {
            id: app_id(path),
            label: app_name(path),
            sf_symbol: None,
            app_path: Some(path.clone()),
            kind: Some(kind),
            present: kind != AppKind::Missing,
        });
    }
    entries.sort_by_key(|entry| {
        order
            .iter()
            .position(|id| *id == entry.id)
            .unwrap_or(usize::MAX)
    });
    entries
}

pub(super) fn hand_over_service(service: &NSSharingService, url: &NSURL) -> bool {
    let items = attachment(url);
    // SAFETY: both calls take the same single file URL.
    unsafe {
        let offered = service.canPerformWithItems(Some(&items));
        if offered {
            service.performWithItems(&items);
        }
        offered
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppKind {
    Web,
    Browser,
    Ordinary,
    Missing,
}

pub(super) fn bundle_kind(id: &str) -> AppKind {
    if id.starts_with("com.google.Chrome.app.") || id.starts_with("com.apple.Safari.WebApp.") {
        AppKind::Web
    } else if [
        "com.google.Chrome",
        "com.apple.Safari",
        "org.mozilla.firefox",
        "com.microsoft.edgemac",
        "company.thebrowser.Browser",
    ]
    .contains(&id)
    {
        AppKind::Browser
    } else {
        AppKind::Ordinary
    }
}

pub fn app_kind(path: &Path) -> AppKind {
    if !path.is_dir()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        return AppKind::Missing;
    }
    let Some(bundle) = path
        .to_str()
        .and_then(|path| NSBundle::bundleWithPath(&NSString::from_str(path)))
    else {
        return AppKind::Missing;
    };
    bundle
        .bundleIdentifier()
        .map_or(AppKind::Missing, |id| bundle_kind(&id.to_string()))
}

pub fn app_name(path: &Path) -> String {
    if path.is_dir() {
        let name = NSFileManager::defaultManager()
            .displayNameAtPath(&NSString::from_str(&path.to_string_lossy()))
            .to_string();
        name.strip_suffix(".app").unwrap_or(&name).to_owned()
    } else {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

pub(super) fn app_icon(path: &Path) -> Retained<NSImage> {
    NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&path.to_string_lossy()))
}

fn app_icon_cache() -> &'static Mutex<HashMap<PathBuf, Option<iced::widget::image::Handle>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<iced::widget::image::Handle>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Drops any cached Retina app icon handle for `path` (e.g. when removed or re-added).
pub fn invalidate_app_icon_cache(path: &Path) {
    if let Ok(mut map) = app_icon_cache().lock() {
        map.remove(path);
    }
}

/// Rasterizes an app's macOS icon once at 40x40 px (20x20 pt at 2x Retina) and
/// caches the RGBA `image::Handle` in memory so reordering rows never encodes
/// 1024 px PNGs or hits disk on the main thread.
pub fn app_icon_handle(path: &Path) -> Option<iced::widget::image::Handle> {
    icon_handle(path, || Some(app_icon(path)))
}

/// The picture macOS gives the system service `id`, as the Share menu shows it.
pub fn service_icon_handle(id: &str) -> Option<iced::widget::image::Handle> {
    icon_handle(Path::new(id), || {
        let mut offered = preferred_services().into_iter();
        offered
            .find(|(known, _)| *known == id)
            .map(|(_, service)| service.image())
    })
}

fn icon_handle(
    path: &Path,
    icon: impl FnOnce() -> Option<Retained<NSImage>>,
) -> Option<iced::widget::image::Handle> {
    if let Some(cached) = app_icon_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(path)
    {
        return cached.clone();
    }
    let rendered = autoreleasepool(|_| icon().and_then(|icon| render_icon_rgba(&icon, 40)));
    app_icon_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path.to_path_buf(), rendered.clone());
    rendered
}

fn render_icon_rgba(icon: &NSImage, side_px: usize) -> Option<iced::widget::image::Handle> {
    autoreleasepool(|_| {
        let rep = crate::bitmap_macos::clear(side_px, side_px, 2.0)?;
        let side_pt = side_px as f64 / 2.0;
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        icon.drawInRect_fromRect_operation_fraction(
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side_pt, side_pt)),
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            1.0,
        );
        ctx.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();

        let bpr = usize::try_from(rep.bytesPerRow()).ok()?;
        // SAFETY: `rep` owns `bpr * side_px` initialized premultiplied RGBA bytes.
        let raw = unsafe { std::slice::from_raw_parts(rep.bitmapData(), bpr * side_px) };
        let mut rgba = Vec::with_capacity(side_px * side_px * 4);
        for y in 0..side_px {
            let row = &raw[y * bpr..y * bpr + side_px * 4];
            for px in row.as_chunks::<4>().0 {
                let a = px[3];
                if a == 0 {
                    rgba.extend_from_slice(&[0, 0, 0, 0]);
                } else if a == 255 {
                    rgba.extend_from_slice(px);
                } else {
                    let a16 = u16::from(a);
                    let unpremul =
                        |c: u8| -> u8 { ((u16::from(c) * 255 + a16 / 2) / a16).min(255) as u8 };
                    rgba.extend_from_slice(&[unpremul(px[0]), unpremul(px[1]), unpremul(px[2]), a]);
                }
            }
        }
        Some(iced::widget::image::Handle::from_rgba(
            side_px as u32,
            side_px as u32,
            rgba,
        ))
    })
}

/// Opens `file` with `app`. A web app cannot open a file, so it opens on its
/// own and Finder shows the file, to be dragged in.
pub(super) fn hand_over_app(app: &Path, file: &Path, url: &NSURL) -> bool {
    let kind = app_kind(app);
    if kind == AppKind::Missing {
        return false;
    }
    let web = kind == AppKind::Web;
    let Some(app_url) = file_url(app) else {
        return false;
    };
    let workspace = NSWorkspace::sharedWorkspace();
    let config = NSWorkspaceOpenConfiguration::new();
    config.setActivates(true);
    let file = file.to_owned();
    let name = app_name(app);
    let callback =
        block2::RcBlock::new(move |_: *mut NSRunningApplication, error: *mut NSError| {
            let leaf = file.file_name().unwrap_or_default().to_string_lossy();
            // SAFETY: Workspace supplies a live NSError for the duration of the block.
            let text = if let Some(error) = unsafe { error.as_ref() } {
                crate::fl!(
                    "share-app-failed",
                    file = leaf.as_ref(),
                    app = name.as_str(),
                    error = error.localizedDescription().to_string()
                )
            } else if web {
                let Some(url) = file_url(&file) else { return };
                NSWorkspace::sharedWorkspace()
                    .activateFileViewerSelectingURLs(&NSArray::from_slice(&[&*url]));
                crate::fl!(
                    "share-web-app-notice",
                    app = name.as_str(),
                    file = leaf.as_ref()
                )
            } else {
                return;
            };
            emit(Event::Notice {
                path: file.clone(),
                text,
            });
        });
    if web {
        workspace.openApplicationAtURL_configuration_completionHandler(
            &app_url,
            &config,
            Some(&callback),
        );
    } else {
        workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
            &NSArray::from_slice(&[url]),
            &app_url,
            &config,
            Some(&callback),
        );
    }
    true
}

pub(super) const HANDED_KEPT: usize = 8;

/// Keeps a photo copy another app may still be reading, until several more
/// have been handed over.
pub(super) fn keep_handed(folder: PhotoFolder) {
    HANDED.with_borrow_mut(|folders| {
        folders.push_back(folder);
        if folders.len() > HANDED_KEPT {
            folders.pop_front();
        }
    });
}

/// The file on screen is not asked about: this runs before the app reports
/// the save, and the reader may have gone to another tab since choosing.
pub(super) fn settle(
    pending: Option<Pending>,
    requested: &Path,
    saved: &Path,
    hand_over: impl FnOnce(&ShareTarget, &Path, &NSURL) -> bool,
) -> bool {
    pending
        .filter(|pending| pending.path == requested)
        .zip(file_url(saved))
        .is_some_and(|(pending, url)| hand_over(&pending.target, saved, &url))
}

pub(super) fn hand_over(target: &ShareTarget, path: &Path, url: &NSURL) -> bool {
    match target {
        ShareTarget::Service(service) => hand_over_service(service, url),
        ShareTarget::App(app) => hand_over_app(app, path, url),
    }
}
