use super::*;

/// The named system services, in their preferred menu order.
pub(super) fn preferred_services() -> Vec<Retained<NSSharingService>> {
    // SAFETY: these AppKit constants are available since macOS 10.8.
    unsafe {
        [
            NSSharingServiceNameSendViaAirDrop,
            NSSharingServiceNameComposeEmail,
            NSSharingServiceNameComposeMessage,
        ]
    }
    .into_iter()
    .filter_map(NSSharingService::sharingServiceNamed)
    .collect()
}

/// A single local file URL is the complete payload for discovery and delivery.
pub(super) fn attachment(url: &NSURL) -> Retained<NSArray> {
    NSArray::from_slice(&[url])
}

/// Stable identifier for a system sharing service in `share-order` / `share-hidden`.
pub fn service_id(service: &NSSharingService) -> String {
    let preferred = preferred_services();
    const KNOWN: [&str; 3] = ["airdrop", "mail", "messages"];
    for (idx, known) in preferred.iter().enumerate() {
        if **known == *service
            && let Some(id) = KNOWN.get(idx)
        {
            return (*id).to_owned();
        }
    }
    format!("service:{}", service.title())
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
    let mut entries = vec![
        ShareEntry {
            id: "airdrop".to_owned(),
            label: "AirDrop".to_owned(),
            sf_symbol: Some("airplayaudio"),
            app_path: None,
            kind: None,
            present: true,
        },
        ShareEntry {
            id: "mail".to_owned(),
            label: "Mail".to_owned(),
            sf_symbol: Some("envelope"),
            app_path: None,
            kind: None,
            present: true,
        },
        ShareEntry {
            id: "messages".to_owned(),
            label: "Messages".to_owned(),
            sf_symbol: Some("message"),
            app_path: None,
            kind: None,
            present: true,
        },
    ];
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
    order_entries(&mut entries, order);
    entries
}

pub fn order_entries<T>(entries: &mut [T], order: &[String])
where
    T: ShareKeyed,
{
    if order.is_empty() {
        return;
    }
    entries.sort_by_key(|entry| {
        order
            .iter()
            .position(|id| id == entry.share_id())
            .unwrap_or(usize::MAX)
    });
}

pub trait ShareKeyed {
    fn share_id(&self) -> &str;
}

impl ShareKeyed for ShareEntry {
    fn share_id(&self) -> &str {
        &self.id
    }
}

pub(super) fn hand_over_service(service: &NSSharingService, url: &NSURL) {
    let items = attachment(url);
    // SAFETY: both calls take the same single file URL.
    unsafe {
        if service.canPerformWithItems(Some(&items)) {
            service.performWithItems(&items);
        }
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
    if let Some(cached) = app_icon_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(path)
    {
        return cached.clone();
    }
    let rendered = render_app_icon_rgba(path, 40);
    app_icon_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path.to_path_buf(), rendered.clone());
    rendered
}

fn render_app_icon_rgba(path: &Path, side_px: usize) -> Option<iced::widget::image::Handle> {
    autoreleasepool(|_| {
        let icon = app_icon(path);
        let bytes_per_row = side_px.checked_mul(4)?;
        // SAFETY: Passing null planes lets AppKit allocate and own the RGBA buffer.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                ptr::null_mut(),
                side_px as isize,
                side_px as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                bytes_per_row as isize,
                32,
            )
        }?;
        let data = rep.bitmapData();
        if data.is_null() {
            return None;
        }
        let bpr = usize::try_from(rep.bytesPerRow()).ok()?;
        let total = bpr.checked_mul(side_px)?;
        // SAFETY: `rep` owns `bpr * side_px` writable bytes at `data`.
        unsafe {
            std::slice::from_raw_parts_mut(data, total).fill(0);
        }
        let side_pt = side_px as f64 / 2.0;
        rep.setSize(NSSize::new(side_pt, side_pt));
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

        // SAFETY: `rep` owns `bpr * side_px` initialized premultiplied RGBA bytes.
        let raw = unsafe { std::slice::from_raw_parts(data, total) };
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
                    let unpremul = |c: u8| -> u8 {
                        ((u16::from(c) * 255 + a16 / 2) / a16).min(255) as u8
                    };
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

#[derive(Debug, PartialEq, Eq)]
pub(super) enum AppHandoff<'a> {
    OpenWith(&'a Path),
    OpenAndReveal(&'a Path),
}

pub(super) fn app_handoff(kind: AppKind, file: &Path) -> Option<AppHandoff<'_>> {
    match kind {
        AppKind::Web => Some(AppHandoff::OpenAndReveal(file)),
        AppKind::Browser | AppKind::Ordinary => Some(AppHandoff::OpenWith(file)),
        AppKind::Missing => None,
    }
}

pub(super) fn hand_over_app(app: &Path, file: &Path, url: &NSURL, folder: Option<PhotoFolder>) -> bool {
    let Some(handoff) = app_handoff(app_kind(app), file) else {
        return false;
    };
    let Some(app_url) = file_url(app) else {
        return false;
    };
    let workspace = NSWorkspace::sharedWorkspace();
    let config = NSWorkspaceOpenConfiguration::new();
    config.setActivates(true);
    let web = matches!(handoff, AppHandoff::OpenAndReveal(_));
    let file = match handoff {
        AppHandoff::OpenWith(file) | AppHandoff::OpenAndReveal(file) => file.to_owned(),
    };
    let name = app_name(app);
    let callback =
        block2::RcBlock::new(move |_: *mut NSRunningApplication, error: *mut NSError| {
            // Capturing the folder holds a native attachment until Workspace
            // finishes the open request, including its error path.
            if web
                && error.is_null()
                && let Some(folder) = &folder
            {
                // Workspace can complete on a short-lived worker queue.
                let folder = folder.clone();
                let hold = block2::RcBlock::new(move || {
                    REVEALED.with_borrow_mut(|folders| folders.push(folder.clone()));
                });
                // SAFETY: the queue copies the block, which owns its folder.
                unsafe {
                    objc2_foundation::NSOperationQueue::mainQueue().addOperationWithBlock(&hold)
                };
            }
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
