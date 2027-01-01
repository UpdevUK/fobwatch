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
        if (event.target.dataset.sent) event.preventDefault();
        event.target.dataset.sent = 'yes';
    });
    addEventListener('pageshow', () => {
        for (const form of document.querySelectorAll('[data-sent]')) delete form.dataset.sent;
    });
})();
