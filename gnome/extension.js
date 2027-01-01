import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import St from 'gi://St';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as Util from 'resource:///org/gnome/shell/misc/util.js';

import {Preview, positionPreview} from './preview.js';

function executable(dir, name) {
    for (const folder of [dir, GLib.get_home_dir() + '/.local/bin', GLib.get_home_dir() + '/.cargo/bin']) {
        const file = GLib.build_filenamev([folder, name]);
        if (GLib.file_test(file, GLib.FileTest.IS_EXECUTABLE))
            return file;
    }
    return GLib.find_program_in_path(name);
}

function appWindow() {
    return global.display.get_tab_list(Meta.TabList.NORMAL_ALL, null)
        .find(window => window.get_wm_class()?.toLowerCase() === 'purr-top');
}

function openSocket(window, cancel) {
    const address = Gio.UnixSocketAddress.new(GLib.get_user_runtime_dir() +
        '/purr-top-' + window.get_pid() + '.sock');
    return new Promise((resolve, reject) => {
        new Gio.SocketClient().connect_async(address, cancel, (client, result) => {
            try {
                resolve(client.connect_finish(result));
            } catch (error) {
                reject(error);
            }
        });
    });
}

function readFrame(stream, cancel) {
    return new Promise((resolve, reject) => {
        stream.read_line_async(GLib.PRIORITY_DEFAULT, cancel, (input, result) => {
            try {
                const [line] = input.read_line_finish_utf8(result);
                if (line === null)
                    throw new Error('Queue connection closed');
                resolve(JSON.parse(line));
            } catch (error) {
                reject(error);
            }
        });
    });
}

export default class PurrTop extends Extension {
    enable() {
        this._backend = GLib.getenv('PURR_TOP_PANEL_BACKEND') ||
            (GLib.getenv('PURR_ADDR') ? 'http' : 'cli');
        const button = this._button = new PanelMenu.Button(0.5, 'purr-top', true);
        button.add_child(new St.Icon({
            gicon: new Gio.FileIcon({file: this.dir.get_child('cat.svg')}),
            icon_size: 24,
        }));
        this._view = new Preview(id => this._launch(id));
        button.preview = this._view.actor;
        Main.layoutManager.addTopChrome(button.preview);
        Main.panel.addToStatusArea('purr-top', button);
        button.connect('notify::allocation', () => {
            if (button.preview.visible)
                positionPreview(button);
        });
        for (const actor of [button, button.preview])
            actor.connect('notify::hover', () => this._hover());
        button.connect('notify::mapped', () => {
            if (!button.mapped)
                this._close();
        });
        button.connect('key-focus-out', () => {
            if (!button.hover && !button.preview.hover)
                this._close();
        });
        button.connect('button-release-event', (_actor, event) => {
            if (event.get_button() !== Clutter.BUTTON_PRIMARY)
                return Clutter.EVENT_PROPAGATE;
            this._launch();
            return Clutter.EVENT_STOP;
        });
        button.connect('key-press-event', (_actor, event) => {
            switch (event.get_key_symbol()) {
            case Clutter.KEY_Return:
            case Clutter.KEY_space:
                this._launch();
                return Clutter.EVENT_STOP;
            case Clutter.KEY_Down:
            case Clutter.KEY_Up:
                this._show();
                return Clutter.EVENT_STOP;
            }
            return Clutter.EVENT_PROPAGATE;
        });
        this._monitors = Main.layoutManager.connect('monitors-changed', () => this._close());
    }

    _clearTimer() {
        if (this._timer) {
            GLib.Source.remove(this._timer);
            this._timer = 0;
        }
    }

    _hover() {
        this._clearTimer();
        const button = this._button;
        const inside = button.hover || button.preview.hover;
        if (inside === !!this._session)
            return;
        // Ignore a pass across the bar. Keep the gap to the preview traversable.
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, inside ? 220 : 180, () => {
            this._timer = 0;
            if (inside)
                this._show();
            else
                this._close();
            return GLib.SOURCE_REMOVE;
        });
    }

    _show() {
        this._clearTimer();
        if (this._session || !this._button.mapped || Main.panel.menuManager.activeMenu)
            return;
        const session = this._session = {cancel: new Gio.Cancellable(), window: appWindow()};
        this._button.add_style_pseudo_class('active');
        this._view.loading(!!(session.window || this._app()));
        // Most local reads finish in one frame. Show a loading state only on
        // slower connections, without flashing a short box on a bottom bar.
        session.loading = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 140, () => {
            session.loading = 0;
            this._reveal(session);
            return GLib.SOURCE_REMOVE;
        });
        // This is a non-modal preview. Leave the original key event untouched.
        this._capture = global.stage.connect('captured-event', (_stage, event) => {
            if (event.type() === Clutter.EventType.KEY_PRESS && event.get_key_symbol() === Clutter.KEY_Escape)
                this._close();
            return Clutter.EVENT_PROPAGATE;
        });
        this._follow(session).catch(() => {
            if (session === this._session) {
                this._view.unavailable(session.window ? 'Window disconnected' : 'Widget unavailable');
                this._reveal(session);
            }
        });
    }

    _app() {
        if (GLib.getenv('PURR_TOP_PANEL_NO_APP') === '1')
            return null;
        return executable(this.path, 'purr-top');
    }

    _reveal(session) {
        if (session.loading) {
            GLib.Source.remove(session.loading);
            session.loading = 0;
        }
        this._button.preview.show();
        positionPreview(this._button);
    }

    async _follow(session) {
        let input;
        if (session.window) {
            const socket = await openSocket(session.window, session.cancel);
            if (this._session !== session) {
                socket.close(null);
                return;
            }
            session.socket = socket;
            input = socket.get_input_stream();
        } else {
            const widget = executable(this.path, 'purr-top-widget');
            if (!widget)
                throw new Error('Missing purr-top-widget');
            session.process = Gio.Subprocess.new(
                [widget, '--backend', this._backend], Gio.SubprocessFlags.STDOUT_PIPE);
            input = session.process.get_stdout_pipe();
        }
        const stream = new Gio.DataInputStream({base_stream: input});
        while (session === this._session) {
            const frame = await readFrame(stream, session.cancel);
            if (session !== this._session)
                return;
            this._button.preview.sessionsource = session.socket ? 'window' : 'widget';
            this._view.update(frame);
            // A custom bar may translate its parent without reallocating our button.
            this._reveal(session);
        }
    }

    _launch(id = null) {
        const session = this._session;
        const window = session?.window ?? appWindow();
        const app = this._app();
        if (window && window.get_compositor_private()) {
            Main.activateWindow(window);
            if (id && session?.socket) {
                const output = session.socket.get_output_stream();
                const bytes = new TextEncoder().encode(id + '\n');
                output.write_all_async(bytes, GLib.PRIORITY_DEFAULT, null, (stream, result) => {
                    try {
                        stream.write_all_finish(result);
                    } catch {
                        // The queue may have closed while the window was being activated.
                    } finally {
                        if (this._session === session)
                            this._close();
                    }
                });
                return;
            }
        } else if (app) {
            const argv = [app, '--backend', this._backend];
            if (id && !session?.window)
                argv.push('--inspect', id);
            Util.spawn(argv);
        } else {
            this._show();
            return;
        }
        this._close();
    }

    _close() {
        this._clearTimer();
        const session = this._session;
        if (!session)
            return;
        this._session = null;
        if (session.loading)
            GLib.Source.remove(session.loading);
        global.stage.disconnect(this._capture);
        session.cancel.cancel();
        session.socket?.close(null);
        if (session.process?.get_identifier())
            session.process.send_signal(15);
        this._button.preview.hide();
        this._button.preview.sessionsource = null;
        this._button.remove_style_pseudo_class('active');
        this._clearTimer();
    }

    disable() {
        this._close();
        Main.layoutManager.disconnect(this._monitors);
        Main.layoutManager.removeChrome(this._button.preview);
        this._button.preview.destroy();
        this._button.destroy();
        this._button = this._view = null;
    }
}
