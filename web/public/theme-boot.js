// Puts `light` or `dark` on <html> before the page paints, so a saved or
// system theme never flashes the other one. A file, not inline: the daemon's
// content security policy refuses inline scripts.
;(function () {
  var saved = null
  try {
    saved = localStorage.getItem('amaru-theme')
  } catch (_) {
    // Private windows may refuse storage.
  }
  var dark =
    saved === 'dark' ||
    (saved !== 'light' && window.matchMedia('(prefers-color-scheme: dark)').matches)
  document.documentElement.classList.add(dark ? 'dark' : 'light')
})()
