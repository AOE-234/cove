// Use the same optional theme preference as the Mac page, before the first paint.
(() => {
  const root = document.documentElement;
  const scheme = matchMedia('(prefers-color-scheme: dark)');
  const key = 'cove-site-theme';
  let saved, manual = false;
  try { saved = localStorage.getItem(key); } catch {}
  function applyTheme() {
    const dark = ['light', 'dark'].includes(saved) ? saved === 'dark' : scheme.matches;
    root.dataset.theme = dark ? 'dark' : 'light';
    document.querySelector('meta[name="theme-color"]').content = dark ? '#1f1b18' : '#f8f4ee';
    document.getElementById('theme')?.setAttribute('aria-label', dark ? 'Switch to light mode' : 'Switch to dark mode');
  }
  applyTheme();
  window.addEventListener('DOMContentLoaded', () => {
    // In an unpacked double-click preview, the parent folder has no homepage.
    if (location.protocol === 'file:') {
      document.querySelectorAll('a[href="../"]').forEach(link => {
        link.href = 'https://aoe-234.github.io/cove/';
      });
      document.querySelectorAll('a[href="../support/"],a[href="../privacy/"]').forEach(link => {
        link.href = 'https://aoe-234.github.io/cove/' + link.getAttribute('href').slice(3);
      });
    }
    const theme = document.getElementById('theme');
    applyTheme();
    theme.hidden = false;
    theme.addEventListener('click', () => {
      saved = root.dataset.theme === 'dark' ? 'light' : 'dark';
      manual = true;
      try { localStorage.setItem(key, saved); } catch {}
      applyTheme();
    });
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
    const ink = document.getElementById('ink');
    const notes = document.querySelector('.notes');
    const updateNotes = () => notes?.classList.toggle('off', !ink.checked);
    if (ink) {
      updateNotes();
      ink.addEventListener('change', updateNotes);
      window.addEventListener('pageshow', updateNotes);
    }

    // Ordinary PNG links still work with scripting disabled or without dialog support.
    const gallery = document.getElementById('gallery');
    if (!gallery.showModal) return;
    const photo = gallery.querySelector('.original');
    const sources = [
      { image: document.getElementById('notebook'), label: 'Notebook' },
      { image: document.getElementById('toolbar'), label: 'Customize toolbar' }
    ];
    let current;
    function show(index) {
      current = (index + sources.length) % sources.length;
      const { image, label } = sources[current];
      photo.src = image.src;
      photo.alt = image.alt;
      gallery.querySelector('#full').href = image.src;
      gallery.querySelector('#shot-title').textContent = label + ' · iPad prototype';
    }
    for (const link of document.querySelectorAll('[data-shot]')) {
      link.setAttribute('aria-haspopup', 'dialog');
      link.addEventListener('click', event => {
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        show(Number(link.dataset.shot));
        gallery.showModal();
      });
    }
    gallery.querySelector('#prev').addEventListener('click', () => show(current - 1));
    gallery.querySelector('#next').addEventListener('click', () => show(current + 1));
    gallery.addEventListener('keydown', event => {
      if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
        event.preventDefault();
        show(current + (event.key === 'ArrowRight' ? 1 : -1));
      }
    });
    gallery.addEventListener('click', event => {
      if (event.target !== gallery) return;
      const rect = gallery.getBoundingClientRect();
      if (event.clientX < rect.left || event.clientX > rect.right ||
          event.clientY < rect.top || event.clientY > rect.bottom) gallery.close();
    });
  });
})();
