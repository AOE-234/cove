(() => {
  const root = document.documentElement;
  const scheme = matchMedia('(prefers-color-scheme: dark)');
  const key = 'cove-site-theme';
  let saved, manual = false;
  try { saved = localStorage.getItem(key); } catch {}
  function applyTheme() {
    const dark = ['light', 'dark'].includes(saved) ? saved === 'dark' : scheme.matches;
    root.dataset.theme = dark ? 'dark' : 'light';
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.content = dark ? '#1f1b18' : '#f8f4ee';
    document.getElementById('theme')?.setAttribute('aria-label', dark ? 'Switch to light mode' : 'Switch to dark mode');
  }
  applyTheme();
  window.addEventListener('DOMContentLoaded', () => {
    const theme = document.getElementById('theme');
    applyTheme();
    if (theme) {
      theme.hidden = false;
      theme.addEventListener('click', () => {
        saved = root.dataset.theme === 'dark' ? 'light' : 'dark';
        manual = true;
        try { localStorage.setItem(key, saved); } catch {}
        applyTheme();
      });
    }
    scheme.addEventListener('change', () => {
      if (!manual && !['light', 'dark'].includes(saved)) applyTheme();
    });
    window.addEventListener('storage', event => {
      if (event.key === key) {
        saved = event.newValue;
        applyTheme();
      }
    });
    window.addEventListener('pageshow', () => {
      let latest;
      try { latest = localStorage.getItem(key); } catch {}
      if (['light', 'dark'].includes(latest)) {
        saved = latest;
        applyTheme();
      } else if (!manual) {
        saved = null;
        applyTheme();
      }
    });
  });
})();
