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

    // Everything `sel` matches, inside open shadow roots too.
    function all(root, sel, out) {
        for (const e of root.querySelectorAll(sel)) out.push(e);
        for (const e of root.querySelectorAll('*'))
            if (e.shadowRoot) all(e.shadowRoot, sel, out);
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

    // Where a link shows: its first line, or the picture in it.
    function box(e) {
        let r = null;
        for (const c of e.getClientRects())
            if (c.width > 2 && c.height > 2) { r = c; break; }
        if (!r && e.firstElementChild) {
            const c = e.firstElementChild.getBoundingClientRect();
            if (c.width > 2 && c.height > 2) r = c;
        }
        return r;
    }

    // The point clicked in a box: its middle, inside the window.
    function middle(r) {
        const x0 = Math.max(r.left, 0), x1 = Math.min(r.right, innerWidth);
        const y0 = Math.max(r.top, 0), y1 = Math.min(r.bottom, innerHeight);
        return [(x0 + x1) / 2, (y0 + y1) / 2];
    }

    // What takes the click in the middle of `e` is `e`: nothing lies over
    // it, and no smaller link in it takes it.
    function takes(e, r) {
        const [x, y] = middle(r);
        if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) return true;
        let h = deepAt(x, y);
        while (h && h !== e) {
            if (h.matches(LINKS)) return h.tagName === 'LABEL' && h.control === e;
            h = parent(h);
        }
        return h === e;
    }

    function kind(e) {
        if (fieldKind(e)) return 'field';
        if (e.matches('a[href],area[href],[role=link]')) return 'link';
        return e.matches('select') ? 'field' : 'button';
    }

    // The nearest link, button or field from (x, y) that way, brought into
    // view: "kind x y w h" and how far it scrolled, or "none".
    function jump(dir, x, y, reach) {
        const dx = { left: -1, right: 1 }[dir] || 0, dy = { up: -1, down: 1 }[dir] || 0;
        const top = dy < 0 ? -reach : 0, end = innerHeight + (dy > 0 ? reach : 0);
        const found = [];
        for (const e of all(document, LINKS, [])) {
            const r = box(e);
            if (!r || r.bottom <= top || r.top >= end || r.right <= 0 || r.left >= innerWidth) continue;
            if (r.left <= x && x < r.right && r.top <= y && y < r.bottom && r.height < innerHeight / 2) continue;
            const cx = (Math.max(r.left, 0) + Math.min(r.right, innerWidth)) / 2, cy = (r.top + r.bottom) / 2;
            const ahead = dy ? (cy - y) * dy : (cx - x) * dx;
            if (ahead <= 2) continue;
            const off = dy ? Math.max(r.left - x, x - r.right, 0) : 4 * Math.max(r.top - y, y - r.bottom, 0);
            found.push([ahead + off, e, r]);
        }
        found.sort((a, b) => a[0] - b[0]);
        for (const [, e, r0] of found) {
            if (!usable(e) || !takes(e, r0)) continue;
            // A label stands for its control only when that one is hidden.
            if (e.tagName === 'LABEL' && (!e.control || usable(e.control) && box(e.control))) continue;
            let r = r0;
            const from = scrollY;
            const by = r.top < EDGE && dy <= 0 ? r.top - 2 * EDGE
                : r.bottom > innerHeight - EDGE && dy >= 0 ? r.bottom + 2 * EDGE - innerHeight : 0;
            if (by) {
                scrollBy({ top: by, behavior: 'instant' });
                r = box(e) || r;
                if (Math.abs(r.top - r0.top) < 1 && (r.top < 0 || r.bottom > innerHeight)) {
                    e.scrollIntoView({ block: 'center', behavior: 'instant' });
                    r = box(e) || r;
                }
                if (!takes(e, r)) continue;
            }
            const x0 = Math.max(r.left, 0), y0 = Math.max(r.top, 0);
            const w = Math.min(r.right, innerWidth) - x0, h = Math.min(r.bottom, innerHeight) - y0;
            if (w < 1 || h < 1) continue;
            return [kind(e), x0, y0, w, h, r.top - r0.top || scrollY - from].join(' ');
        }
        return 'none';
    }

    // Fields.

    const TYPES = { text: 'text', search: 'search', email: 'email', url: 'url', tel: 'tel', password: 'password', number: 'number' };

    function fieldKind(e) {
        if (!e || e.readOnly || e.disabled) return '';
        if (e.tagName === 'TEXTAREA') return 'long';
        if (e.tagName === 'INPUT') {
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
        .filter(e => fieldKind(e) && usable(e) && box(e));

    function beside(e, on) {
        const f = fields(), i = f.indexOf(e);
        return i < 0 ? null : f[on ? i + 1 : i - 1];
    }

    let cur = null, rev = 0, known = '', touched = -1e9, mine = false;

    function put(e, s) {
        const old = text(e);
        if (old === s) return;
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
        const r = e.getBoundingClientRect();
        let m = {
            t: 'field', kind: fieldKind(e), label: name(e), hint: (e.placeholder || '').slice(0, 80),
            max: e.maxLength > 0 ? e.maxLength : 0, more: !!beside(e, true),
            x: r.left, y: r.top, w: r.width, h: r.height, text: known, framed: window !== window.top,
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
                known = s;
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

    // Where the page is, once a frame at most.
    if (window === window.top) {
        let due = false, said = '';
        const at = target => {
            if (due) return;
            due = true;
            requestAnimationFrame(() => {
                due = false;
                const d = document.scrollingElement;
                if (!d) return;
                let y = scrollY, max = d.scrollHeight - innerHeight;
                // A page that scrolls a part of itself in place of the whole.
                if (max < 2 && target instanceof Element && target.clientHeight > innerHeight / 2) {
                    y = target.scrollTop;
                    max = target.scrollHeight - target.clientHeight;
                }
                const s = Math.round(y) + ' ' + Math.max(0, Math.round(max));
                if (s !== said) post({ t: 'at', at: said = s });
            });
        };
        addEventListener('scroll', e => at(e.target), { capture: true, passive: true });
        addEventListener('load', () => at(null));
        addEventListener('DOMContentLoaded', () => at(null));
        addEventListener('resize', () => at(null));
    }

    globalThis.gh0st = { jump };
})();
