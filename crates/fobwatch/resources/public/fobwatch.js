// The pages work without this file. It only makes them quicker to use.
(() => {
    const ask = async (url, signal, body) => {
        const answer = await fetch(url, {
            signal,
            body,
            method: body ? 'POST' : 'GET',
            // A redirect leads to the login, which has no place inside a page.
            redirect: 'error',
            headers: { 'X-Requested-With': 'XMLHttpRequest', Accept: '*/*' },
        });
        if (answer.status !== 200) throw new Error(`Status ${answer.status}`);

        return answer.text();
    };

    // The list follows what somebody types.
    for (const form of document.querySelectorAll('[data-search]')) {
        const results = document.getElementById(form.dataset.search);
        const announce = document.querySelector('[data-announce]');
        let timer;
        let request;

        const search = async () => {
            request?.abort();
            request = new AbortController();
            const { signal } = request;
            const url = new URL(form.action);
            for (const [name, value] of new FormData(form)) if (value) url.searchParams.set(name, value);
            try {
                results.innerHTML = await ask(url, signal);
                history.replaceState(null, '', url);
                if (announce) announce.textContent = results.querySelector('[data-found]')?.textContent ?? '';
            } catch {
                if (!signal.aborted) form.submit();
            }
        };

        form.addEventListener('input', () => {
            clearTimeout(timer);
            timer = setTimeout(search, 250);
        });
        form.addEventListener('submit', (event) => {
            event.preventDefault();
            clearTimeout(timer);
            search();
        });
        form.classList.add('live');
    }

    // The form of a task shows the next runs while somebody fills it in.
    for (const form of document.querySelectorAll('[data-preview]')) {
        const fields = form.querySelector('[data-timing]');
        const shows = form.querySelector('[data-shows]');
        let timer;
        let request;

        const preview = async () => {
            request?.abort();
            request = new AbortController();
            const { signal } = request;
            // Nothing else leaves the page before it is saved, least of all a password.
            const body = new URLSearchParams();
            for (const [name, value] of new FormData(form)) {
                if (name === '_token' || name === 'timezone' || name.startsWith('timing[')) body.append(name, value);
            }
            try {
                shows.innerHTML = await ask(form.dataset.preview, signal, body);
            } catch {
                if (!signal.aborted) shows.replaceChildren();
            }
        };
        fields.addEventListener('input', () => {
            clearTimeout(timer);
            timer = setTimeout(preview, 300);
        });
        preview();

        const pick = (name, values) => {
            for (const field of fields.querySelectorAll(`[name="timing[${name}]"]`)) {
                field.checked = values.includes(field.value);
            }
        };
        const presets = fields.querySelector('[data-presets]');
        presets.hidden = false;
        presets.addEventListener('click', ({ target }) => {
            if (target.localName !== 'button') return;
            const weekly = target.value === 'weekly';
            const months = { quarterly: ['1', '4', '7', '10'], yearly: ['1'] }[target.value] ?? [];
            pick('every', ['day']);
            pick('days', [target.value === 'daily' ? 'all' : weekly ? 'week' : 'month']);
            pick('weekdays][', weekly ? ['monday'] : []);
            pick('months][', months);
            for (const name of ['last_day', 'last_weekday']) pick(name, []);
            fields.querySelector('[name="timing[month_days]"]').value = '1';
            for (const field of fields.querySelectorAll('[name="timing[months][]"]')) field.closest('details').open = months.length > 0;
            preview();
        });
    }

    // The page of a run follows it until it ends. Only what has changed is replaced, so that somebody can select the
    // output or scroll through it meanwhile.
    for (const page of document.querySelectorAll('[data-live]')) {
        const update = (html) => {
            const answer = document.createElement('div');
            answer.innerHTML = html;
            const parts = page.querySelectorAll('[data-part]');
            answer.querySelectorAll('[data-part]').forEach((fresh, index) => {
                const old = parts[index];
                const [before, after] = [old, fresh].map((part) => part.querySelector('[data-output]'));
                if (before && after) {
                    const atEnd = before.scrollHeight - before.scrollTop - before.clientHeight < 40;
                    // Of a long output only the end is kept, so its beginning goes while more comes.
                    before.normalize();
                    const text = before.firstChild;
                    const fits = (gone) => gone >= 0 && after.textContent.startsWith(text.data.slice(gone));
                    const gone = text ? text.data.indexOf(after.textContent.slice(0, 500)) : -1;
                    if (text && fits(0)) {
                        text.appendData(after.textContent.slice(text.length));
                    } else if (text && fits(gone)) {
                        const { scrollTop, scrollHeight } = before;
                        text.deleteData(0, gone);
                        // The browser may already have moved, because the text got shorter.
                        before.scrollTop = scrollTop - (scrollHeight - before.scrollHeight);
                        text.appendData(after.textContent.slice(text.length));
                        const note = fresh.querySelector('[data-note]');
                        if (note && !old.querySelector('[data-note]')) before.before(note);
                    } else {
                        old.replaceWith(fresh);
                    }
                    const output = page.querySelector('[data-output]');
                    if (atEnd) output.scrollTop = output.scrollHeight;
                } else if (old.outerHTML !== fresh.outerHTML) {
                    old.replaceWith(fresh);
                }
            });
        };
        const follow = async () => {
            if (!page.querySelector('[data-active]')) return;
            if (!document.hidden) {
                try {
                    update(await ask(location.href));
                } catch {
                    document.querySelector('[data-broken]').hidden = false;
                    return;
                }
                const { says } = page.querySelector('[data-says]').dataset;
                document.title = `${says} · Fobwatch`;
                if (!page.querySelector('[data-active]')) document.querySelector('[data-announce]').textContent = says;
            }
            setTimeout(follow, 2000);
        };
        setTimeout(follow, 1000);
    }

    // The browser only lets a page copy over https, or on the same computer.
    if (navigator.clipboard) {
        const show = () => { for (const button of document.querySelectorAll('[data-copy]')) button.hidden = false; };
        show();
        for (const page of document.querySelectorAll('[data-live]')) new MutationObserver(show).observe(page, { childList: true, subtree: true });
        document.addEventListener('click', async ({ target }) => {
            if (!target.matches?.('[data-copy]')) return;
            await navigator.clipboard.writeText(document.querySelector('[data-output]').textContent);
            const label = target.textContent;
            if (label === target.dataset.copied) return;
            target.textContent = target.dataset.copied;
            setTimeout(() => { target.textContent = label; }, 1500);
        });
    }

    // Whoever fills in a time means the choice beside it.
    for (const field of document.querySelectorAll('[data-chooses]')) {
        field.addEventListener('input', () => {
            const choice = field.form.querySelector(`[type=radio][value="${field.dataset.chooses}"]`);
            if (choice) choice.checked = true;
        });
    }

    // A second click while the first is on its way would do the thing twice.
    document.addEventListener('submit', (event) => {
        if (event.defaultPrevented || event.target.method !== 'post') return;
        const { dataset } = event.target;
        if (dataset.sent) return event.preventDefault();
        dataset.sent = 'yes';
        // Whoever stopped the page from loading can try again.
        setTimeout(() => delete dataset.sent, 5000);
    });
    addEventListener('pageshow', () => {
        for (const form of document.querySelectorAll('[data-sent]')) delete form.dataset.sent;
    });
})();
