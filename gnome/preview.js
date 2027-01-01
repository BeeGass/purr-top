import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import Pango from 'gi://Pango';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const vertical = Clutter.Orientation.VERTICAL;
const center = Clutter.ActorAlign.CENTER;
const graphite = {
    Running: '#34d399', Guest: '#a78bfa', Pending: '#e09f3e',
    track: '#3a3f4b', ink: '#9ba1ae',
};
const paper = {
    Running: '#0f8a5f', Guest: '#6d4aff', Pending: '#b97714',
    track: '#d5d1c7', ink: '#575b66',
};

// Anchor to the actor, not the primary monitor or a particular panel plugin.
export function positionPreview(button) {
    const actor = button.preview;
    const monitor = Main.layoutManager.findMonitorForActor(button) ?? Main.layoutManager.primaryMonitor;
    const [bx, by] = button.container.get_transformed_position();
    const [bw, bh] = button.container.get_transformed_size();
    const [, width] = actor.get_preferred_width(-1);
    const [, height] = actor.get_preferred_height(width);
    const gap = 8 * St.ThemeContext.get_for_stage(global.stage).scale_factor;
    const right = monitor.x + monitor.width;
    const bottom = monitor.y + monitor.height;
    const clamp = (value, min, max) => Math.round(Math.max(min, Math.min(max, value)));
    const topEdge = by - monitor.y;
    const bottomEdge = bottom - by - bh;
    const leftEdge = bx - monitor.x;
    const rightEdge = right - bx - bw;
    const side = Math.min(leftEdge, rightEdge) < Math.min(topEdge, bottomEdge);
    // Some bars center a small button inside a wider padded strip. Include
    // the surrounding strip's thickness while keeping the icon as the center.
    const axis = side ? 0 : 1;
    let start = side ? bx : by;
    let end = start + (side ? bw : bh);
    for (let parent = button.container.get_parent(); parent; parent = parent.get_parent()) {
        const size = parent.get_transformed_size()[axis];
        if (size > (side ? monitor.width : monitor.height) / 3)
            break;
        const offset = parent.get_transformed_position()[axis];
        start = Math.min(start, offset);
        end = Math.max(end, offset + size);
    }
    let x = bx + (bw - width) / 2;
    let y = by + (bh - height) / 2;
    if (side)
        x = leftEdge < rightEdge ? end + gap : start - width - gap;
    else
        y = topEdge < bottomEdge ? end + gap : start - height - gap;
    actor.set_position(clamp(x, monitor.x + gap, right - width - gap),
        clamp(y, monitor.y + gap, bottom - height - gap));
}

function label(parent, text, style, expand = false) {
    const actor = new St.Label({text, style_class: style, y_align: center, x_expand: expand});
    actor.clutter_text.single_line_mode = true;
    actor.clutter_text.ellipsize = Pango.EllipsizeMode.END;
    parent.add_child(actor);
    return actor;
}

function box(parent, style) {
    const actor = new St.BoxLayout({style_class: style});
    parent.add_child(actor);
    return actor;
}

function paint(parent, style, draw) {
    const area = new St.DrawingArea({style_class: style, y_align: center});
    area.connect('repaint', () => {
        const cr = area.get_context();
        try {
            draw(cr, ...area.get_surface_size());
        } finally {
            cr.$dispose();
        }
    });
    parent.add_child(area);
    return area;
}

function color(cr, hex) {
    const rgb = Number.parseInt(hex.slice(1), 16);
    cr.setSourceRGB((rgb >> 16) / 255, ((rgb >> 8) & 255) / 255, (rgb & 255) / 255);
}

function mark(cr, width, height, status, palette) {
    cr.translate(width / 2, height / 2);
    const scale = Math.min(width, height) / 16;
    cr.scale(scale, scale);
    cr.setLineWidth(1.45);
    color(cr, palette[status]);
    const circle = (x, y, r) => cr.arc(x, y, r, 0, 2 * Math.PI);
    if (status === 'Guest') {
        circle(-2.6, -1.8, 4.3);
        cr.stroke();
        circle(2.6, 1.8, 4.3);
        cr.stroke();
    } else {
        circle(0, 0, 6);
        cr.stroke();
        if (status === 'Running') {
            circle(0, 0, 2.6);
            cr.fill();
        } else {
            cr.moveTo(0, -3.6);
            cr.lineTo(0, 0);
            cr.lineTo(2.5, 1.6);
            cr.stroke();
        }
    }
}

function meters(cr, width, height, cards, palette) {
    if (!cards.length)
        return;
    const step = Math.min(height * 0.54, width / cards.length);
    let x = width - cards.length * step;
    for (const {owner, guest} of cards) {
        let end = height;
        const segment = (size, fill) => {
            color(cr, fill);
            cr.rectangle(Math.round(x), end - size, Math.max(1, Math.round(step * 0.72)), size);
            cr.fill();
            end -= size;
        };
        segment(height, palette.track);
        end = height;
        if (owner === null) {
            end = height * 0.55;
            segment(height * 0.1, palette.ink);
        } else {
            segment(height * owner / 100, palette.Running);
            segment(Math.min(end, height * guest / 100), palette.Guest);
        }
        x += step;
    }
}

function clock(seconds) {
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor(seconds / 60) % 60;
    return [hours, minutes].map(n => String(n).padStart(2, '0')).join(':');
}

class JobRow {
    constructor(parent, launch) {
        this.button = new St.Button({style_class: 'purr-job', x_expand: true});
        this.button.connect('clicked', () => launch(this.job.id));
        parent.add_child(this.button);
        const line = new St.BoxLayout({style_class: 'purr-line', x_expand: true});
        this.button.set_child(line);
        this.mark = paint(line, 'purr-mark', (cr, w, h) =>
            mark(cr, w, h, this.job.status, this.palette));
        this.name = label(line, '', 'purr-name', true);
        this.id = label(line, '', 'purr-id');
        const time = box(line, 'purr-runtime');
        time.orientation = vertical;
        time.y_align = center;
        this.time = label(time, '', 'purr-time');
        this.meter = paint(time, 'purr-track', (cr, w, h) => {
            const ratio = this.job.limit ? Math.min(this.job.elapsed / this.job.limit, 1) : 0;
            color(cr, this.palette.track);
            cr.rectangle(0, 0, w, h);
            cr.fill();
            color(cr, this.palette.ink);
            cr.rectangle(0, 0, ratio * w, h);
            cr.fill();
        });
    }

    update(job, palette, enabled) {
        const previous = this.job;
        const themeChanged = this.palette !== palette;
        this.button.visible = !!job;
        if (!job) {
            this.job = null;
            return;
        }
        this.job = job;
        this.palette = palette;
        if (this.enabled !== enabled) {
            this.enabled = enabled;
            this.button.reactive = enabled;
            this.button.track_hover = enabled;
        }
        const statusChanged = job.status !== previous?.status;
        const timingChanged = job.elapsed !== previous?.elapsed || job.limit !== previous?.limit;
        if (themeChanged || statusChanged)
            this.mark.queue_repaint();
        if (themeChanged || timingChanged)
            this.meter.queue_repaint();
        // The exact ratio can change many times before the displayed minute.
        if (!previous || statusChanged || job.name !== previous.name || job.id !== previous.id ||
            Math.floor(job.elapsed / 60) !== Math.floor(previous.elapsed / 60) ||
            job.limit !== previous.limit) {
            this.name.text = job.name || 'Untitled job';
            this.id.text = '#' + job.id;
            const elapsed = job.status === 'Pending' ? '—' : clock(job.elapsed);
            this.time.text = elapsed + ' / ' + (job.limit ? clock(job.limit) : '—');
            this.button.accessible_name = [this.name.text, this.id.text, job.status, this.time.text].join(', ');
        }
    }
}

export class Preview {
    constructor(launch) {
        this._interface = new Gio.Settings({schema_id: 'org.gnome.desktop.interface'});
        this.actor = new St.BoxLayout({
            orientation: vertical, visible: false, reactive: true, track_hover: true,
            style_class: 'purr-preview', accessible_name: 'purr-top jobs',
        });
        const header = box(this.actor, 'purr-header');
        label(header, 'purr-top', 'purr-title');
        this.connection = label(header, '', 'purr-source', true);
        this.cards = paint(header, 'purr-meters', (cr, w, h) =>
            meters(cr, w, h, this.data?.cards ?? [], this.palette));
        this.gpu = label(header, '', 'purr-capacity');
        this.stats = box(this.actor, 'purr-stats');
        this.counts = ['Running', 'Pending', 'Guest'].map(state => {
            const cell = box(this.stats, 'purr-stat');
            const symbol = paint(cell, 'purr-key', (cr, w, h) =>
                mark(cr, w, h, state, this.palette));
            label(cell, state === 'Guest' ? 'Guests' : state, 'purr-subtle');
            const value = label(cell, '', 'purr-value');
            return {symbol, value};
        });
        this.message = label(this.actor, '', 'purr-message');
        this.rows = Array.from({length: 5}, () => new JobRow(this.actor, launch));
        const footer = box(this.actor, 'purr-footer');
        this.cpu = label(footer, '', 'purr-subtle', true);
        this.open = new St.Button({style_class: 'purr-open'});
        const content = new St.BoxLayout({style_class: 'purr-stat'});
        label(content, 'Open purr-top', 'purr-action');
        content.add_child(new St.Icon({icon_name: 'go-next-symbolic', icon_size: 13}));
        this.open.set_child(content);
        this.open.connect('clicked', () => launch());
        footer.add_child(this.open);
        this.more = label(footer, '', 'purr-subtle');
    }

    loading(canOpen) {
        this.open.visible = canOpen;
        this.update({backend: '', summary: null, offline: false, light: this.palette === paper});
    }

    unavailable(message) {
        this.update({backend: '', summary: null, offline: true});
        this.message.text = message;
    }

    update(frame) {
        const light = frame.light ?? (this._interface.get_string('color-scheme') !== 'prefer-dark');
        const previous = this.data;
        const themeChanged = this.palette !== (light ? paper : graphite);
        this.palette = light ? paper : graphite;
        if (themeChanged)
            this.actor.style_class = 'purr-preview' + (light ? ' purr-paper' : '');
        const accent = frame.accent?.[Number(light)];
        if (accent && accent !== this.accent && /^#[a-f0-9]{6}$/i.test(accent)) {
            this.accent = accent;
            this.open.style = 'color: ' + accent + ';';
        }
        const data = this.data = frame.summary;
        if (this.backend !== frame.backend || this.offline !== frame.offline) {
            this.backend = frame.backend;
            this.offline = frame.offline;
            this.connection.text = frame.offline ? ['Offline', frame.backend].filter(Boolean).join(' · ') : frame.backend;
            this.connection.style_class = frame.offline ? 'purr-source purr-offline' : 'purr-source';
        }
        this.cards.visible = !!data?.cards.length;
        if (data?.cards.length && (themeChanged || data.cards.length !== previous?.cards.length ||
            data.cards.some((c, i) => c.owner !== previous.cards[i].owner || c.guest !== previous.cards[i].guest)))
            this.cards.queue_repaint();
        this.gpu.text = data ? 'GPU  ' + (data.total_gpus === null ? '—' :
            data.allocated_gpus + '/' + data.total_gpus) : '';
        this.stats.visible = !!data;
        const totals = [data?.running, data?.pending, data?.guests];
        this.counts.forEach(({symbol, value}, i) => {
            value.text = String(totals[i] ?? '');
            if (themeChanged)
                symbol.queue_repaint();
        });
        this.message.visible = !data?.jobs.length;
        this.message.text = data ? 'No jobs running or waiting' :
            (frame.offline ? 'Scheduler unavailable · Retrying' : 'Reading the queue…');
        this.rows.forEach((row, i) => row.update(data?.jobs[i], this.palette, this.open.visible));
        const extra = data ? data.running + data.pending - data.jobs.length : 0;
        this.cpu.text = data ? data.cpus + ' / ' + (data.total_cpus ?? '—') + ' CPUs' : '';
        if (frame.offline && data)
            this.cpu.text = 'Last known queue';
        else if (extra > 0 && this.open.visible)
            this.cpu.text += '   ·   ' + extra + (extra === 1 ? ' more job' : ' more jobs');
        this.more.text = extra ? '+' + extra + ' more' : '';
        this.more.visible = !this.open.visible && extra > 0;
        return themeChanged || previous?.jobs.length !== data?.jobs.length;
    }
}
