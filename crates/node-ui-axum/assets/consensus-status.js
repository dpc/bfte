// Keep the shell and its Alpine state intact: only replace the status values.
document.addEventListener('alpine:init', () => {
    Alpine.data('consensusStatus', () => ({
        message: 'Updating status…',
        active: false,
        blocked: false,
        pending: false,
        timer: null,
        controller: null,
        init() { this.start(); },
        destroy() { this.stop(); },
        start() {
            if (this.active || this.blocked || document.hidden) return;
            this.active = true;
            if (!this.pending) this.connect();
        },
        stop() {
            this.active = false;
            clearTimeout(this.timer);
            this.controller?.abort();
        },
        async connect() {
            if (!this.active || this.pending) return;
            this.pending = true;
            this.controller = new AbortController();
            const controller = this.controller;
            let timeout, renew = false;
            const heartbeat = () => {
                clearTimeout(timeout);
                timeout = setTimeout(() => controller.abort(), 45000);
            };
            heartbeat();
            try {
                const response = await fetch(this.$el.dataset.statusUrl, {
                    headers: { Accept: 'text/event-stream' },
                    credentials: 'same-origin',
                    cache: 'no-store',
                    redirect: 'manual',
                    signal: controller.signal,
                });
                if (response.type === 'opaqueredirect' || response.status === 401 || response.status === 403) {
                    this.blocked = true;
                    this.active = false;
                    this.message = 'Session or node state changed. Reload to continue.';
                    return;
                }
                if (!response.ok || !response.headers.get('content-type')?.startsWith('text/event-stream')) {
                    throw new Error('Invalid status stream');
                }
                const reader = response.body.getReader();
                const decoder = new TextDecoder();
                let buffer = '', data = '', event = '';
                while (this.active && !controller.signal.aborted) {
                    const { value, done } = await reader.read();
                    if (done) throw new Error('Status stream ended');
                    if (!this.active || controller.signal.aborted) return;
                    heartbeat();
                    buffer += decoder.decode(value, { stream: true });
                    if (buffer.length + data.length > 65536) throw new Error('Status event too large');
                    let end;
                    while ((end = buffer.indexOf('\n')) !== -1) {
                        const line = buffer.slice(0, end).replace(/\r$/, '');
                        buffer = buffer.slice(end + 1);
                        if (line.startsWith('data:')) {
                            data += line.slice(5).replace(/^ /, '') + '\n';
                        } else if (line.startsWith('event:')) {
                            event = line.slice(6).replace(/^ /, '');
                        } else if (line === '') {
                            if (data !== '') {
                                if (event === 'renew') {
                                    renew = true;
                                    return;
                                }
                                if (event === '' || event === 'message') this.update(data);
                            }
                            data = '';
                            event = '';
                        }
                    }
                }
            } catch (_) {
                if (this.active) this.message = 'Status disconnected; showing last values. Reconnecting…';
            } finally {
                controller.abort();
                clearTimeout(timeout);
                this.controller = null;
                this.pending = false;
                if (this.active) this.timer = setTimeout(() => this.connect(), renew ? 0 : 5000);
            }
        },
        update(data) {
            const document = new DOMParser().parseFromString(data, 'text/html');
            const values = document.getElementById('consensus-status-values');
            if (!values || document.body.children.length !== 1) throw new Error('Invalid status response');
            this.$el.querySelector('#consensus-status-values').replaceWith(values);
            this.message = 'Live status connected.';
        },
    }));
});
