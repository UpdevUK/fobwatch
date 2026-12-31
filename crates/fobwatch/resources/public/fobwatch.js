// The pages work without this file. It only makes them quicker to use.
(() => {
    const ask = async (url, signal) => {
        const answer = await fetch(url, {
            signal,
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
