// What gh0st-webd runs in every frame, in a world of its own the page
// can't see: finding the next link, and typing into a field from outside.
// It says things with post() and hears commands as the answers to polls,
// so a field in a frame from another site works the same.
(() => {
    'use strict';
    if (globalThis.gh0st) return;
    const post = m => webkit.messageHandlers.gh0st.postMessage(m);

    const LINKS = 'a[href],area[href],button,input:not([type=hidden]),select,textarea,summary,' +
        'label,video,audio[controls],[contenteditable=""],[contenteditable=true],[onclick],' +
        '[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=option],' +
        '[role=radio],[role=switch],[role=combobox],[role=textbox],[tabindex]:not([tabindex^="-"])';
    // An edge this close hides a target: scroll it further in.
    const EDGE = 26;

    // Open shadow roots under `root`. Looked for again only when the
    // number of elements there changed.
    const roots = new WeakMap(), live = document.getElementsByTagName('*');
    function inner(root) {
        const n = root === document ? live.length : root.querySelectorAll('*').length;
        const was = roots.get(root);
        if (was && was.n === n) return was.in;
        const found = [];
        for (const e of root.querySelectorAll('*')) if (e.shadowRoot) found.push(e.shadowRoot);
        roots.set(root, { n, in: found });
        return found;
    }

    // Everything `sel` matches, inside open shadow roots too.
    function all(root, sel, out) {
        out.push(...root.querySelectorAll(sel));
        for (const r of inner(root)) all(r, sel, out);
        return out;
    }

    function parent(e) {
        const root = e.getRootNode();
        return e.parentElement || (root instanceof ShadowRoot ? root.host : null);
    }

    function deepAt(x, y) {
        let e = document.elementFromPoint(x, y);
        while (e && e.shadowRoot) {
            const n = e.shadowRoot.elementFromPoint(x, y);
            if (!n || n === e) break;
            e = n;
        }
        return e;
    }

    function active() {
        let e = document.activeElement;
        while (e && e.shadowRoot && e.shadowRoot.activeElement) e = e.shadowRoot.activeElement;
        return e;
    }

    const usable = e => !e.disabled && e.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    // Asking where something is lays it out, and a long page leaves whole
    // chapters without: this asks first whether it is laid out.
    const laid = e => e.checkVisibility({ contentVisibilityAuto: true });
    // A hit can be up to a pixel outside: boxes sit between pixels.
    const holds = (r, x, y) => r.left - 1 <= x && x <= r.right + 1 && r.top - 1 <= y && y <= r.bottom + 1;

    // The link, button or field that takes a click at (x, y).
    function target(x, y) {
        let e = deepAt(x, y);
        while (e && !e.matches(LINKS)) e = parent(e);
        // A label stands for its control only when that one is hidden.
        while (e && (e.disabled || e.tagName === 'LABEL' && (!e.control || usable(e.control) && e.control.clientWidth > 2)))
            for (e = parent(e); e && !e.matches(LINKS);) e = parent(e);
        return e;
    }

    // The box of `e` around a place: one line of a link, or a picture in it.
    function box(e, x, y) {
        for (const r of e.getClientRects()) if (r.width > 2 && r.height > 2 && holds(r, x, y)) return r;
        const r = deepAt(x, y).getBoundingClientRect();
        return holds(r, x, y) ? r : new DOMRect(x - 8, y - 8, 16, 16);
    }

    // The places looked at, nearest first: on ahead as far as the screen
    // is wide or tall, and off to the side.
    let grid = { of: '' };
    function places(tall, wide, high) {
        const of = [tall, wide, high].join();
        if (grid.of === of) return grid.at;
        const w = wide / 27, h = high / 21, at = [];
        for (let i = 1; i <= (tall ? 21 : 27); i++)
            for (let k = tall ? -27 : -3; k <= (tall ? 27 : 3); k++)
                at.push(tall ? [k * w, i * h, i * h + Math.abs(k * w)] : [i * w, k * h, i * w + 4 * Math.abs(k * h)]);
        at.sort((a, b) => a[2] - b[2]);
        grid = { of, at };
        return at;
    }

    // Hit tests cost the same on any page; asking each of a long page's
    // links where it is does not.
    function near(dir, x, y, w, h) {
        const tall = dir === 'up' || dir === 'down', on = dir === 'up' || dir === 'left' ? -1 : 1;
        const seen = new Set([target(x, y)]);
        for (const [dx, dy] of places(tall, w, h)) {
            const px = x + (tall ? dx : dx * on), py = y + (tall ? dy * on : dy);
            if (px < 0 || px >= innerWidth || py < 0 || py >= innerHeight) continue;
            const e = target(px, py);
            if (!e || seen.has(e)) continue;
            seen.add(e);
            if (usable(e)) return [e, box(e, px, py), px, py];
        }
        return null;
    }

    function kind(e) {
        if (fieldKind(e) || e.matches('select')) return 'field';
        return e.matches('a[href],area[href],[role=link]') ? 'link' : 'button';
    }

    // The nearest link, button or field from (x, y) that way on a screen of
    // `w` by `h`, brought into view: "kind x y w h", or "none". When the page had to scroll,
    // "later", and the answer comes once that is painted.
    function jump(dir, x, y, reach, w, h) {
        const from = scrollY, dy = { up: -1, down: 1 }[dir] || 0;
        let hit = near(dir, x, y, w, h);
        // The window may be taller than the screen: more of the page is
        // there before it has to scroll.
        if (!hit && (dy > 0 && y + h >= innerHeight || dy < 0 && y < h)) {
            scrollBy({ top: dy * reach, behavior: 'instant' });
            const by = scrollY - from;
            if (by > 0) hit = near(dir, x, innerHeight - by, w, h);
            if (by < 0) hit = near(dir, x, -by, w, h);
        }
        if (!hit) {
            scrollTo({ top: from, behavior: 'instant' });
            return 'none';
        }
        let [e, r, px, py] = hit;
        // Clear of the edge, and no further than that takes.
        const by = r.top < EDGE && dy <= 0 ? r.top - 2 * EDGE
            : r.bottom > innerHeight - EDGE && dy >= 0 ? r.bottom + 2 * EDGE - innerHeight
            : scrollY > from ? Math.max(from - scrollY, r.bottom + 2 * EDGE - innerHeight)
            : scrollY < from ? Math.min(from - scrollY, r.top - 2 * EDGE) : 0;
        const y0 = scrollY;
        if (by) scrollBy({ top: by, behavior: 'instant' });
        py += y0 - scrollY;
        if (scrollY === from) return place(e, px, py);
        requestAnimationFrame(() => requestAnimationFrame(() => post({ t: 'spot', s: place(e, px, py) })));
        return 'later';
    }

    // The part of a target in the window, its middle where a click takes.
    function place(e, px, py) {
        if (target(px, py) !== e) return 'none';
        const r = box(e, px, py);
        let x = Math.max(r.left, 0), y = Math.max(r.top, 0);
        let w = Math.min(r.right, innerWidth) - x, h = Math.min(r.bottom, innerHeight) - y;
        if (target(x + w / 2, y + h / 2) !== e) {
            w = 2 * Math.min(px - x, x + w - px);
            h = 2 * Math.min(py - y, y + h - py);
            x = px - w / 2;
            y = py - h / 2;
        }
        return [kind(e), x, y, Math.max(w, 1), Math.max(h, 1)].join(' ');
    }

    // Where the link at (x, y) goes, or nothing.
    function link(x, y) {
        let e = deepAt(x, y);
        while (e && !e.matches('a[href],area[href]')) e = parent(e);
        const to = e && (e.href.baseVal ?? e.href); // An SVG link's is an object.
        return to ? new URL(to, document.baseURI).href : '';
    }

    // The left edge of the text at (x, y), if a screen `w` wide can show a
    // line of it whole, or ''. That is its widest box that fits, or its own
    // lines in a box that doesn't.
    function column(x, y, w) {
        let left = '';
        for (let e = deepAt(x, y); e && e !== document.body; e = parent(e)) {
            const r = e.getBoundingClientRect();
            if (r.width > w) {
                if (left !== '') break;
                for (const n of e.childNodes) {
                    if (n.nodeType !== Node.TEXT_NODE || !n.data.trim()) continue;
                    const lines = document.createRange();
                    lines.selectNodeContents(n);
                    const t = lines.getBoundingClientRect();
                    if (y >= t.top && y <= t.bottom) return t.left;
                }
                break;
            }
            if (getComputedStyle(e).display !== 'inline') left = r.left;
        }
        return left;
    }

    // The match Find is at: it is the page's selection.
    function marked() {
        const s = getSelection();
        if (!s.rangeCount) return '';
        const r = s.getRangeAt(0).getBoundingClientRect();
        return [r.left, r.top, r.width, r.height].join(' ');
    }

    // Fields.

    // WebKit may have no such types and make them text. The page still gets
    // one whole or not at all: half a date is none.
    const DAY = '\\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\\d|3[01])', HOUR = '([01]\\d|2[0-3]):[0-5]\\d';
    const DATES = {
        date: ['date', DAY], time: ['time', HOUR], month: ['month', '\\d{4}-(0[1-9]|1[0-2])'],
        week: ['week', '\\d{4}-W(0[1-9]|[1-4]\\d|5[0-3])'], 'datetime-local': ['datetime', DAY + 'T' + HOUR],
    };
    const dates = e => e.tagName === 'INPUT' && DATES[(e.getAttribute('type') || '').toLowerCase()];
    const TYPES = { text: 'text', search: 'search', email: 'email', url: 'url', tel: 'tel', password: 'password', number: 'number' };

    function fieldKind(e) {
        if (!e || e.readOnly || e.disabled) return '';
        if (e.tagName === 'TEXTAREA') return 'long';
        if (e.tagName === 'INPUT') {
            const date = dates(e);
            if (date) return date[0];
            const k = TYPES[e.type] || '';
            if (k === 'text' && e.inputMode && TYPES[e.inputMode]) return TYPES[e.inputMode];
            return k === 'text' && (e.enterKeyHint === 'search' || e.name === 'q') ? 'search' : k;
        }
        return e.isContentEditable ? 'long' : '';
    }

    const text = e => e.isContentEditable ? e.innerText : e.value;

    function name(e) {
        const by = (e.getAttribute('aria-labelledby') || '').split(' ').map(i => e.getRootNode().getElementById?.(i)?.innerText);
        const s = e.getAttribute('aria-label') || by.filter(Boolean).join(' ') || e.labels?.[0]?.innerText || e.title || '';
        return s.replace(/\s+/g, ' ').trim().replace(/\s*[:*]+$/, '').slice(0, 60);
    }

    // Fields a person can see, in the page's order.
    const fields = () => all(document, 'input,textarea,[contenteditable=""],[contenteditable=true]', [])
        .filter(e => fieldKind(e) && usable(e) && laid(e) && e.getClientRects().length);

    function beside(e, on) {
        const f = fields(), i = f.indexOf(e);
        return i < 0 ? null : f[on ? i + 1 : i - 1];
    }

    // For a field of a sign-in form, the name typed in the form so far. A
    // new password has none to look up.
    function signIn(e) {
        const form = fields().filter(f => f.form === e.form), i = form.indexOf(e);
        const secret = f => f && f.type === 'password' && f.autocomplete !== 'new-password';
        if (!e.type || window !== window.top) return null;
        if (secret(e)) {
            const names = form.slice(0, i).filter(f => ['text', 'email', 'tel'].includes(fieldKind(f)));
            return names.length ? names.pop().value : '';
        }
        return secret(form[i + 1]) || /\busername\b/.test(e.autocomplete) ? '' : null;
    }

    let cur = null, rev = 0, known = '', touched = -1e9, mine = false;

    function putDate(e, s) {
        if (s && !RegExp(`^${dates(e)[1]}$`).test(s)) return;
        e.value = s;
        for (const t of ['input', 'change']) e.dispatchEvent(new Event(t, { bubbles: true, composed: true }));
    }

    function put(e, s) {
        const old = text(e);
        if (old === s) return;
        if (dates(e)) return putDate(e, s);
        mine = true;
        try {
            if (e.isContentEditable) {
                getSelection().selectAllChildren(e);
                document.execCommand(s ? 'insertText' : 'delete', false, s);
            } else {
                // Only what changed, so the page hears a letter typed.
                let a = 0, b = 0;
                while (a < old.length && a < s.length && old[a] === s[a]) a++;
                while (b < old.length - a && b < s.length - a && old[old.length - 1 - b] === s[s.length - 1 - b]) b++;
                let part = s.slice(a, s.length - b);
                try {
                    e.setSelectionRange(a, old.length - b);
                } catch {
                    // Email and number fields have no selection to set.
                    e.select();
                    part = s;
                }
                document.execCommand(part ? 'insertText' : 'delete', false, part);
                if (e.value !== s && !(e.maxLength > 0 && s.length > e.maxLength)) {
                    e.value = s;
                    e.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText', data: part }));
                }
            }
        } finally {
            mine = false;
        }
    }

    // The page changed the text itself: a card number's spaces, a pick
    // from its own list.
    function tell() {
        if (!cur) return;
        const t = text(cur);
        if (t !== known) {
            known = t;
            post({ t: 'value', rev, text: t });
        }
    }

    function gone() {
        cur = null;
        post({ t: 'gone' });
    }

    async function type(e) {
        cur = e;
        rev = 0;
        // Above the field the app draws at the foot of the screen.
        const room = +await post({ t: 'room' }).catch(() => 0);
        if (cur !== e) return;
        if (room) {
            const b = e.getBoundingClientRect(), h = Math.min(b.height, room - 8);
            if (b.top < 4 || b.top + h > room - 4)
                scrollBy({ top: b.top - Math.max(4, (room - h) / 2), behavior: 'instant' });
        }
        known = text(e);
        const r = e.getBoundingClientRect(), who = signIn(e);
        let m = {
            t: 'field', kind: fieldKind(e), label: name(e), hint: (e.placeholder || '').slice(0, 80),
            max: e.maxLength > 0 ? e.maxLength : 0, more: !!beside(e, true),
            x: r.left, y: r.top, w: r.width, h: r.height, text: known, framed: window !== window.top,
            login: who !== null, who: who || '',
        };
        while (cur === e) {
            let c;
            try { c = await post(m); } catch { return; }
            if (cur !== e) return;
            m = { t: 'poll' };
            const [verb, n, ...rest] = c.split('\t'), s = rest.join('\t');
            if (!e.isConnected) return gone();
            if (verb === 'set') {
                if (active() !== e) e.focus({ preventScroll: true });
                put(e, s);
                rev = +n;
                known = dates(e) ? text(e) : s;
                tell();
            } else if (verb === 'next' || verb === 'prev') {
                const to = beside(e, verb === 'next');
                if (!to) return gone();
                cur = null;
                to.focus({ preventScroll: true });
                return void type(to);
            } else if (verb === 'go') {
                // Its text is in: a real Enter comes next.
                cur = null;
                return void post({ t: 'enter' });
            } else if (verb === 'done') {
                cur = null;
                return;
            }
        }
    }

    // A field opens for typing only when a person's click led to it, soon
    // after: not when a page puts the focus there by itself.
    function look() {
        const e = active();
        if (e && e !== cur && fieldKind(e)) type(e);
    }
    addEventListener('mousedown', e => { if (e.isTrusted) touched = performance.now(); }, true);
    addEventListener('click', e => { if (e.isTrusted) setTimeout(look, 0); }, true);
    addEventListener('focusin', () => {
        if (!cur && performance.now() - touched < 900) setTimeout(look, 0);
    }, true);
    addEventListener('focusout', () => setTimeout(() => {
        if (cur && active() !== cur) gone();
    }, 60), true);
    addEventListener('input', () => { if (!mine) setTimeout(tell, 0); }, true);
    addEventListener('keyup', e => { if (e.isTrusted) setTimeout(tell, 30); }, true);

    // Sound and video.

    const clips = () => all(document, 'video,audio', []);
    const plays = e => !e.paused && !e.ended;

    // How much of it is on the screen.
    function shown(e) {
        const r = e.getBoundingClientRect();
        return Math.max(0, Math.min(r.right, innerWidth) - Math.max(r.left, 0)) *
            Math.max(0, Math.min(r.bottom, innerHeight) - Math.max(r.top, 0));
    }

    // What the keys act on: the one that plays, or fills the most.
    function clip() {
        const by = e => (plays(e) ? 1e9 : 0) + shown(e);
        return clips().sort((a, b) => by(b) - by(a))[0];
    }

    // Does it, and says where the clip's file is.
    function media(verb, n) {
        const e = clip();
        if (!e) return '';
        if (verb === 'play' && plays(e)) e.pause();
        else if (verb === 'play') e.play().catch(() => { });
        else if (verb === 'seek' && Number.isFinite(e.duration))
            e.currentTime = Math.min(Math.max(e.currentTime + n, 0), e.duration);
        else if (verb === 'full' && document.fullscreenElement) document.exitFullscreen();
        else if (verb === 'full' && e.tagName === 'VIDEO') e.requestFullscreen().catch(() => { });
        const src = e.currentSrc || e.src || e.querySelector('source')?.src || '';
        return /^https?:/.test(src) ? src : '';
    }

    let heard = '';
    function count() {
        const c = clips(), s = [c.length > 0, c.some(e => plays(e) && e.tagName === 'VIDEO')].join(' ');
        if (s !== heard && (heard || c.length)) post({ t: 'media', s: heard = s });
    }
    for (const t of ['play', 'playing', 'pause', 'ended', 'emptied', 'loadedmetadata'])
        document.addEventListener(t, () => setTimeout(count, 0), true);
    addEventListener('load', count);

    // Where the page is, and how far down it goes.
    let part = null;
    function whereabouts() {
        const d = document.scrollingElement;
        let y = scrollY, max = d ? d.scrollHeight - innerHeight : 0;
        // A page that scrolls a part of itself in place of the whole.
        if (max < 2 && part instanceof Element && part.clientHeight > innerHeight / 2) {
            y = part.scrollTop;
            max = part.scrollHeight - part.clientHeight;
        }
        return Math.round(y) + ' ' + Math.max(0, Math.round(max));
    }

    // It is told before the frame it is painted in, and once a frame at most.
    if (window === window.top) {
        let due = false, said = '';
        const tell = () => {
            const s = whereabouts();
            if (s !== said) post({ t: 'at', at: said = s });
        };
        const at = target => {
            part = target || part;
            if (due) return;
            due = true;
            requestAnimationFrame(() => {
                due = false;
                tell();
            });
        };
        if (document.documentElement) new ResizeObserver(tell).observe(document.documentElement);
        addEventListener('scroll', e => at(e.target), { capture: true, passive: true });
        addEventListener('load', () => at(null));
        addEventListener('DOMContentLoaded', () => at(null));
        addEventListener('resize', () => at(null));
        document.addEventListener('fullscreenchange', () => post({ t: 'full', on: !!document.fullscreenElement }), true);
    }

    globalThis.gh0st = { column, jump, link, marked, media, whereabouts };
})();
