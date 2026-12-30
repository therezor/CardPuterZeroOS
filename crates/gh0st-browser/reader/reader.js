// The page's article as a page of its own, or nothing. Readability.js runs
// before this in the same function; LOOK is the app's colours.
const found = new Readability(document.cloneNode(true)).parse();
if (!found || found.length < 250) return '';
const esc = s => (s || '').replace(/[&<>"]/g, c => `&#${c.charCodeAt()};`);
const by = [found.byline, found.siteName].filter(Boolean).join(', ').slice(0, 120);
return `<!doctype html><html lang="${esc(found.lang)}" dir="${found.dir === 'rtl' ? 'rtl' : 'ltr'}">
<meta charset=utf-8><meta name=viewport content="width=device-width">
<meta http-equiv=Content-Security-Policy content="script-src 'none';frame-src 'none';object-src 'none';form-action 'none'">
<title>${esc(found.title)}</title>
<style>
:root{color-scheme:${LOOK.dark ? 'dark' : 'light'}}
body{margin:8px 10px 24px;background:${LOOK.bg};color:${LOOK.fg};font:17px/1.45 sans-serif;overflow-wrap:anywhere}
h1{font-size:22px;line-height:1.25;margin:4px 0}h2{font-size:19px}h3,h4{font-size:17px}
.by{color:${LOOK.dim};font-size:15px;margin:0 0 12px}a{color:${LOOK.link}}
img,video,svg,table{max-width:100%;height:auto}figure{margin:12px 0}figcaption{color:${LOOK.dim};font-size:15px}
pre{white-space:pre-wrap;font-size:15px}table{display:block;overflow-x:auto}blockquote{margin:8px 0;padding-left:10px;border-left:3px solid ${LOOK.link}}
</style>
<h1>${esc(found.title)}</h1>${by ? `<p class=by>${esc(by)}</p>` : ''}${found.content}`;
