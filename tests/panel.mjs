import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Shell from 'gi://Shell';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {sleep} from 'resource:///org/gnome/shell/ui/scripting.js';

export const METRICS = {};

function check(condition, message) {
    if (!condition)
        throw new Error(message);
}

async function waitFor(condition, message) {
    const deadline = GLib.get_monotonic_time() + 10_000_000;
    while (!condition()) {
        check(GLib.get_monotonic_time() < deadline, message);
        await sleep(32);
    }
}

function center(actor) {
    const [x, y] = actor.get_transformed_position();
    const [width, height] = actor.get_transformed_size();
    return [Math.round(x + width / 2), Math.round(y + height / 2)];
}

function *labels(actor) {
    if (actor instanceof St.Label)
        yield actor;
    for (const child of actor.get_children())
        yield* labels(child);
}

async function capture(path, icon, preview, monitor) {
    const [ix, iy] = icon.get_transformed_position();
    const [iw, ih] = icon.get_transformed_size();
    const [px, py] = preview.get_transformed_position();
    const [pw, ph] = preview.get_transformed_size();
    const x = Math.max(monitor.x, Math.floor(Math.min(ix, px) - 12));
    const y = Math.max(monitor.y, Math.floor(Math.min(iy, py) - 12));
    const right = Math.min(monitor.x + monitor.width, Math.ceil(Math.max(ix + iw, px + pw) + 12));
    const bottom = Math.min(monitor.y + monitor.height, Math.ceil(Math.max(iy + ih, py + ph) + 12));
    const stream = Gio.File.new_for_path(path).replace(null, false, Gio.FileCreateFlags.NONE, null);
    try {
        await new Shell.Screenshot().screenshot_area(x, y, right - x, bottom - y, stream);
    } finally {
        stream.close(null);
    }
}

async function testBottomBar(icon, monitor, move, outside, screenshot) {
    const height = 44;
    const bar = new St.BoxLayout({
        style: 'background-color: #151619;',
        width: monitor.width,
        height,
        x: monitor.x,
        y: monitor.y + monitor.height - height,
    });
    const container = icon.container;
    const parent = container.get_parent();
    const index = parent.get_children().indexOf(container);
    bar.add_child(new St.Widget({x_expand: true}));
    parent.remove_child(container);
    bar.add_child(container);
    Main.layoutManager.addTopChrome(bar);
    try {
        await waitFor(() => icon.mapped && center(icon)[1] >= bar.y, 'Icon did not move to the bottom bar');
        move(...center(icon));
        await waitFor(() => icon.preview?.mapped && icon.preview.width > 0, 'Bottom-bar hover did not open the preview');
        const preview = icon.preview;
        await waitFor(() => [...labels(preview)].some(label => label.text === 'embed-corpus'), 'Bottom-bar preview did not load jobs');
        await sleep(32);

        const [x, y] = preview.get_transformed_position();
        const [width, previewHeight] = preview.get_transformed_size();
        const [iconX, iconY] = center(icon);
        const gap = bar.y - (y + previewHeight);
        check(gap >= -1 && gap <= 24 && iconY >= bar.y && x <= iconX && iconX <= x + width,
            `Preview was not anchored above the bottom icon (gap ${gap}px)`);
        check(x >= monitor.x - 1 && y >= monitor.y - 1 &&
            x + width <= monitor.x + monitor.width + 1 && y + previewHeight <= bar.y + 1,
            'Bottom-bar preview extended past the monitor bounds');
        if (screenshot)
            await capture(`${screenshot.replace(/\.png$/i, '')}-bottom.png`, icon, preview, monitor);
        move(...outside);
        await waitFor(() => !preview.visible, 'Bottom-bar preview stayed open after the pointer left');
    } finally {
        bar.remove_child(container);
        parent.insert_child_at_index(container, index);
        Main.layoutManager.removeChrome(bar);
        bar.destroy();
    }
}

async function testSideBars(icon, monitor, move, outside) {
    const container = icon.container;
    const parent = container.get_parent();
    const index = parent.get_children().indexOf(container);
    const bar = new St.Bin({width: 44, height: 48, y: monitor.y + Math.floor(monitor.height / 2)});
    parent.remove_child(container);
    bar.set_child(container);
    Main.layoutManager.addTopChrome(bar);
    try {
        for (const left of [true, false]) {
            bar.x = left ? monitor.x : monitor.x + monitor.width - bar.width;
            await waitFor(() => icon.mapped && Math.abs(center(icon)[0] - bar.x - bar.width / 2) < 2,
                'Side panel allocation failed');
            move(...center(icon));
            const preview = icon.preview;
            await waitFor(() => preview.mapped && preview.has_allocation() && preview.height > 300,
                'Side panel did not show the queue');
            await sleep(64);
            const [x, y] = preview.get_transformed_position();
            const gap = left ? x - (bar.x + bar.width) : bar.x - (x + preview.width);
            check(gap >= 0 && gap < 24 && y >= monitor.y &&
                y + preview.height <= monitor.y + monitor.height,
            `Side panel at ${bar.x} opened at ${x},${y} with gap ${gap} and icon at ${center(icon)}`);
            // A panel can animate its parent while the button keeps its own
            // allocation. Keep the pointer over the preview during the move.
            move(...center(preview));
            await sleep(80);
            bar.translation_y = 48;
            await sleep(1300);
            check(preview.mapped && Math.abs(center(preview)[1] - center(icon)[1]) <= 1,
                'An open preview lost its anchor when the host panel moved');
            bar.translation_y = 0;
            move(...outside);
            await waitFor(() => !preview.visible, 'Side panel stayed open after the pointer left');
        }
    } finally {
        bar.set_child(null);
        parent.insert_child_at_index(container, index);
        Main.layoutManager.removeChrome(bar);
        bar.destroy();
    }
}

function appWindow() {
    return global.get_window_actors().map(actor => actor.get_meta_window())
        .find(window => window?.get_wm_class() === 'purr-top');
}

async function clickJob(icon, pointer, move, name) {
    let job;
    await waitFor(() => {
        if (!icon.preview?.mapped)
            return false;
        job = [...labels(icon.preview)].find(label => label.text === name);
        return !!job;
    }, 'The job did not become clickable');
    await waitFor(() => job.has_allocation() && job.width > 0, 'The job has no allocation');
    await sleep(64);
    move(...center(job));
    await sleep(80);
    check(job.get_parent().get_parent().hover, 'Pointer did not enter the row');
    pointer.notify_button(GLib.get_monotonic_time(), 1, Clutter.ButtonState.PRESSED);
    await sleep(48);
    pointer.notify_button(GLib.get_monotonic_time(), 1, Clutter.ButtonState.RELEASED);
    await waitFor(() => !icon.preview.visible, 'Click did not reach the job');
}

async function testAppHandoff(icon, pointer, move, outside) {
    await waitFor(() => icon.mapped && center(icon)[1] < Main.layoutManager.primaryMonitor.y + 80,
        'The cat did not return to the top bar');
    await sleep(64);
    move(...center(icon));
    await clickJob(icon, pointer, move, 'embed-corpus');
    await waitFor(appWindow, 'Clicking the job did not open purr-top');
    try {
        move(...outside);
        await waitFor(() => !icon.preview.visible, 'Preview did not dismiss on launch');
        move(...center(icon));
        await waitFor(() => icon.preview?.mapped && icon.preview.sessionsource === 'window',
            'The preview did not switch to the running window’s socket');
        await clickJob(icon, pointer, move, 'resnet-eval');
        await sleep(350);
        check(global.get_window_actors().filter(a => a.get_meta_window()?.get_wm_class() === 'purr-top').length === 1,
            'Job inspection opened a duplicate app');
    } finally {
        appWindow()?.delete(global.get_current_time());
        await waitFor(() => !appWindow(), 'The desktop app did not shut down');
        await sleep(150);
    }
}

export async function run() {
    await waitFor(() => Main.panel.statusArea['purr-top']?.mapped, 'purr-top panel icon never loaded');
    const icon = Main.panel.statusArea['purr-top'];
    const monitor = Main.layoutManager.primaryMonitor;
    const seat = global.stage.get_context().get_backend().get_default_seat();
    const pointer = seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);
    const keyboard = seat.create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
    const move = (x, y) => pointer.notify_absolute_motion(GLib.get_monotonic_time(), x, y);
    const outside = [monitor.x + Math.floor(monitor.width / 2), monitor.y + monitor.height - 72];
    const screenshot = GLib.getenv('PURR_TOP_PANEL_SCREENSHOT');
    const hasApp = GLib.getenv('PURR_TOP_PANEL_NO_APP') !== '1' && !!GLib.find_program_in_path('purr-top');
    if (GLib.getenv('PURR_TOP_PANEL_PAPER') === '1') {
        const config = GLib.build_filenamev([GLib.get_user_config_dir(), 'purr-top']);
        GLib.mkdir_with_parents(config, 0o700);
        GLib.file_set_contents(config + '/settings.json', '{"light":true}');
    }

    Main.overview.hide();
    await waitFor(() => !Main.overview.visible, 'Could not dismiss the overview');
    // Wait for the Shell's startup transition and the first panel allocation.
    await sleep(650);
    move(...outside);
    await sleep(60);
    await waitFor(() => !icon.preview?.visible && icon.width > 0, 'Preview began open');

    const focus = new St.Button({can_focus: true, opacity: 0});
    Main.uiGroup.add_child(focus);
    focus.grab_key_focus();
    let escapeReceived = false;
    focus.connect('key-press-event', (_actor, event) => {
        escapeReceived ||= event.get_key_symbol() === Clutter.KEY_Escape;
        return Clutter.EVENT_PROPAGATE;
    });
    try {
        check(global.stage.key_focus === focus, 'Could not establish initial keyboard focus');
        move(...center(icon));
        await waitFor(() => icon.preview?.mapped, 'Preview did not open on hover');
        const preview = icon.preview;
        await waitFor(() => {
            const text = [...labels(preview)].map(label => label.text).join('\n');
            const expected = ['purr-top', 'Mock cluster', 'embed-corpus'];
            if (hasApp)
                expected.push('Open purr-top');
            return expected.every(label => text.includes(label));
        }, 'Preview did not show the mock queue');
        check(global.stage.key_focus === focus, 'Hover stole keyboard focus');
        check(preview.has_style_class_name('purr-paper') === (GLib.getenv('PURR_TOP_PANEL_PAPER') === '1'),
            'The preview did not follow the saved appearance');
        check(preview.get_children().some(actor => actor.has_style_class_name('purr-footer') &&
            actor.get_children().some(child => child instanceof St.Button && child.visible)) === !!hasApp,
            'Open action did not match the available programs');

        await waitFor(() => preview.has_allocation() && preview.height > 300,
            'Queue did not finish laying out its rows');
        const [ix, iy] = center(icon);
        const [px, py] = center(preview);
        for (let step = 1; step <= 5; step++) {
            move(ix + (px - ix) * step / 5, iy + (py - iy) * step / 5);
            await sleep(25);
        }
        // Cross a real mock tick after the hover allocation settles. Static
        // symbols must not redraw just because an elapsed meter changed.
        await sleep(150);
        let symbols = 0;
        let meters = 0;
        const counts = [];
        function observe(actor) {
            if (actor.has_style_class_name?.('purr-key') || actor.has_style_class_name?.('purr-mark'))
                counts.push([actor, actor.connect('repaint', () => symbols++)]);
            if (actor.has_style_class_name?.('purr-track'))
                counts.push([actor, actor.connect('repaint', () => meters++)]);
            actor.get_children().forEach(observe);
        }
        observe(preview);
        await waitFor(() => meters > 0, 'Live elapsed meter stopped updating');
        await sleep(60);
        counts.forEach(([actor, signal]) => actor.disconnect(signal));
        print(`Panel tick redrew ${symbols} status symbols and ${meters} elapsed meters`);
        check(symbols === 0, 'A static status symbol was repainted on a telemetry tick');
        check(preview.mapped, 'Preview closed while the pointer was inside it');
        check(global.stage.key_focus === focus, 'Traversing the preview stole keyboard focus');

        if (screenshot)
            await capture(screenshot, icon, preview, monitor);

        keyboard.notify_keyval(GLib.get_monotonic_time(), Clutter.KEY_Escape, Clutter.KeyState.PRESSED);
        keyboard.notify_keyval(GLib.get_monotonic_time(), Clutter.KEY_Escape, Clutter.KeyState.RELEASED);
        await waitFor(() => !preview.visible, 'Escape did not close the preview');
        check(escapeReceived, 'The focused control did not receive Escape');

        move(...outside);
        await sleep(60);
        move(...center(icon));
        await waitFor(() => preview.mapped, 'Preview did not reopen on a fresh hover');
        move(...outside);
        await waitFor(() => !preview.visible, 'Preview stayed open after the pointer left');
        await testBottomBar(icon, monitor, move, outside, screenshot);
        await testSideBars(icon, monitor, move, outside);
        if (GLib.getenv('PURR_TOP_PANEL_WITH_APP') === '1')
            await testAppHandoff(icon, pointer, move, outside);
    } finally {
        focus.destroy();
    }

    print('purr-top hover previews passed on all four screen edges');
}
