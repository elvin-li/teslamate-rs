(function () {
  try {
    var mode = localStorage.getItem('tm-theme-mode') || 'system';
    var rawStyle = localStorage.getItem('tm-theme-style') || 'default';
    var styleMap = {
      default: 'default',
      graphite: 'graphite',
      ocean: 'ocean',
      forest: 'forest',
      sunset: 'sunset',
      lavender: 'lavender',
      midnight: 'ocean',
      nord: 'graphite',
      crimson: 'graphite',
      emerald: 'forest',
      amber: 'sunset',
    };
    var style = Object.prototype.hasOwnProperty.call(styleMap, rawStyle) ? styleMap[rawStyle] : 'default';
    if (style !== rawStyle) localStorage.setItem('tm-theme-style', style);
    var density = localStorage.getItem('tm-density') || 'comfortable';
    var lang = localStorage.getItem('tm-lang');
    if (lang) document.documentElement.lang = lang;
    document.documentElement.setAttribute('data-density', density);
    var resolved =
      mode === 'light' || mode === 'dark'
        ? mode
        : window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches
        ? 'dark'
        : 'light';
    document.documentElement.setAttribute('data-theme', resolved);
    document.documentElement.setAttribute('data-style-theme', style);
    var meta = document.querySelector('meta[name="color-scheme"]');
    if (meta) meta.setAttribute('content', mode === 'light' || mode === 'dark' ? mode : 'light dark');
  } catch (e) {}
})();
