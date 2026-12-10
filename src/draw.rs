use crate::app::*;
use crate::bench::BenchResult;
use crate::charts::{self, Chart, Kind, Palette};
use crate::collect::proc::Proc;
use crate::collect::system::*;
use crate::diskscan::CATEGORIES;
use crate::util::*;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Cell, Clear, Paragraph, Row, Table, Wrap};
use ratatui::Frame;
use std::collections::VecDeque;
use std::io::Write;

pub fn copy_osc52(text: &str) {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = text.as_bytes();
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    let mut so = std::io::stdout();
    let _ = write!(so, "\x1b]52;c;{out}\x07");
    let _ = so.flush();
}

fn accent(a: &App) -> Color {
    if a.s.light_theme { Color::Blue } else { Color::Cyan }
}

fn level_color(a: &App, p: f32) -> Color {
    charts::level(a, p as f64)
}

fn block<'a>(title: impl Into<String>, a: &App) -> Block<'a> {
    Block::default().borders(Borders::ALL).title(Span::styled(format!(" {} ", title.into()), Style::new().fg(accent(a)).add_modifier(Modifier::BOLD)))
}

/// Load chart (0–100 %) of one history, colored by level.
fn load_chart(f: &mut Frame, area: Rect, title: String, h: &VecDeque<u64>, a: &App) {
    Chart::new(Kind::Percent, block(title, a)).history("", h, 1.0, None).render(f, area, a);
}

/// Element-wise sum of several histories, aligned on their newest sample.
fn sum_hist<'a>(hs: impl Iterator<Item = &'a VecDeque<u64>>) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for h in hs {
        if h.len() > out.len() {
            let mut v = vec![0.0; h.len() - out.len()];
            v.append(&mut out);
            out = v;
        }
        let off = out.len() - h.len();
        for (i, &x) in h.iter().enumerate() {
            out[off + i] += x as f64;
        }
    }
    out
}

fn line(label: &str, value: String) -> Line<'static> {
    Line::from(vec![Span::styled(format!("{label:<26}"), Style::new().fg(Color::DarkGray)), Span::raw(value)])
}

pub fn draw(f: &mut Frame, a: &mut App) {
    let area = f.area();
    // full-screen sensor graph: no sidebar, no status bar
    if a.page == P_THERMAL && a.thermal_full {
        thermal_fullscreen(f, area, a);
        overlays(f, area, a);
        return;
    }
    let rows = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(3), Constraint::Length(if a.s.status_bar { 1 } else { 0 })]).split(area);
    let cols = if a.s.sidebar {
        Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(20), Constraint::Min(20)]).split(rows[0])
    } else {
        Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(0), Constraint::Min(20)]).split(rows[0])
    };
    if a.s.sidebar {
        sidebar(f, cols[0], a);
    }
    let c = cols[1];
    match a.page {
        P_SUMMARY => summary(f, c, a),
        P_PROCESSES => processes(f, c, a),
        P_PERF => performance(f, c, a),
        P_APPHIST => app_history(f, c, a),
        P_STARTUP => startup(f, c, a),
        P_USERS => users(f, c, a),
        P_SERVICES => services(f, c, a),
        P_SYSINFO => sysinfo(f, c, a),
        P_POWER => power(f, c, a),
        P_THERMAL => thermals(f, c, a),
        P_BATTERY => battery(f, c, a),
        P_RECORDER => recorder(f, c, a),
        P_CONN => connections(f, c, a),
        P_FILES => open_files(f, c, a),
        P_APPS => installed(f, c, a),
        P_DRIVERS => drivers(f, c, a),
        P_HEALTH => health(f, c, a),
        P_DISK => disk_space(f, c, a),
        P_BENCH => benchmarks(f, c, a),
        _ => settings(f, c, a),
    }
    if a.s.status_bar {
        status(f, rows[1], a);
    }
    overlays(f, area, a);
}

fn sidebar(f: &mut Frame, area: Rect, a: &App) {
    let lines: Vec<Line> = PAGES
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let busy = if a.loading(i) { " …" } else { "" };
            let rec = if i == P_RECORDER && a.rec.as_ref().map_or(false, |r| r.active) { " ●" } else { "" };
            let st = if i == a.page { Style::new().fg(Color::Black).bg(accent(a)).add_modifier(Modifier::BOLD) } else { Style::new() };
            Line::from(Span::styled(format!(" {n}{busy}{rec}"), st))
        })
        .collect();
    f.render_widget(Paragraph::new(lines).block(block("RustyTM", a)), area);
}

fn hints(a: &App) -> &'static str {
    match a.page {
        // only list the keys that act on the selected device
        P_PERF => match dev_kinds(a).get(a.perf_dev) {
            Some(Dev::Cpu) => "↑↓ device  g graph mode  K kernel times  ? help",
            Some(Dev::Mem) | None => "↑↓ device  ? help",
            Some(_) => "↑↓ device  c combined  ? help",
        },
        P_PROCESSES => "Enter details  F open files  x terminate  X tree  K kill  p/c stop/cont  s signal  n nice  a affinity  t tree  e exited  </> sort  o order  / filter  ? help",
        P_STARTUP => "Space enable/disable  r reload  / filter",
        P_USERS => "l lock  d disconnect  M manage accounts  r reload",
        P_SERVICES => "s start  x stop  R restart  e enable/disable  g process  r reload  / filter",
        P_SYSINFO => "↑↓ scroll  E export  r reload",
        P_THERMAL => "↑↓ sensor  v dashboard/single  f/Enter full screen  / filter",
        P_BATTERY => "↑↓ battery  (the graphs fill in as time passes; forecast = current power held constant)",
        P_RECORDER => "r record/stop  s save  d discard  Enter replay  o open file  (replay: Space play  ,/. step  x close)",
        P_CONN => "a all  l listening  p public  t IPC  g process  r reload  / filter",
        P_FILES => "a all  f d v p s i o type  t/T cycle  P this process only  Enter details  g process  C copy  r reload  / filter",
        P_APPS => "u uninstall  p packages without desktop entries  r reload  / filter",
        P_HEALTH => "r reload",
        P_DRIVERS => "Enter details  l loaded only  r reload  / filter",
        P_DISK => "Enter scan mount  c choose folder  Space pause  x stop  v view",
        P_BENCH => "a all  c cpu  d disk  g gpu  i internet  f folder  C clear  Esc cancel",
        P_SETTINGS => "Enter/Space change",
        P_APPHIST => "C clear  / filter",
        _ => "Tab/←→ pages  ? help  q quit",
    }
}

fn status(f: &mut Frame, area: Rect, a: &App) {
    let left = match &a.msg {
        Some((m, _)) => Span::styled(m.clone(), Style::new().fg(Color::Yellow)),
        None => Span::styled(hints(a), Style::new().fg(Color::DarkGray)),
    };
    let right = format!(" CPU {:.0}%  MEM {}  Up {} ", a.cpu.overall, bytes(a.mem.used as f64), uptime_str(uptime_secs()));
    let w = right.chars().count() as u16;
    let parts = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Min(1), Constraint::Length(w)]).split(area);
    f.render_widget(Paragraph::new(Line::from(left)), parts[0]);
    f.render_widget(Paragraph::new(right).alignment(Alignment::Right), parts[1]);
}

// ───────────── generic table ─────────────

#[allow(clippy::too_many_arguments)]
pub fn table(f: &mut Frame, area: Rect, title: String, headers: &[&str], widths: &[Constraint], rows: Vec<Vec<String>>, sel: usize, off: &mut usize, a: &App) {
    let total = rows.len();
    let mut rows: Vec<Option<Vec<String>>> = rows.into_iter().map(Some).collect();
    table_lazy(f, area, title, headers, widths, total, |i| rows[i].take().unwrap_or_default(), sel, off, a);
}

/// Like `table`, but only the rows that fit on screen are built: `row(i)` is called for visible indices only.
#[allow(clippy::too_many_arguments)]
pub fn table_lazy(f: &mut Frame, area: Rect, title: String, headers: &[&str], widths: &[Constraint], total: usize, mut row: impl FnMut(usize) -> Vec<String>, sel: usize, off: &mut usize, a: &App) {
    let h = area.height.saturating_sub(3) as usize;
    // a selection past the end means "no selection": keep the view at the top
    if sel >= total {
        *off = 0;
    } else {
        if sel < *off {
            *off = sel;
        }
        if h > 0 && sel >= *off + h {
            *off = sel + 1 - h;
        }
    }
    let body: Vec<Row> = (*off..total.min(*off + h))
        .map(|i| (i, row(i)))
        .map(|(i, r)| {
            let selected = i == sel;
            let st = if selected { Style::new().fg(Color::Black).bg(accent(a)) } else { Style::new() };
            let cells: Vec<Cell> = r
                .into_iter()
                .enumerate()
                .map(|(c, v)| if selected { Cell::from(v) } else { let cs = cell_style(a, c, &v); Cell::from(Span::styled(v, cs)) })
                .collect();
            Row::new(cells).style(st)
        })
        .collect();
    let t = Table::new(body, widths.to_vec())
        .header(Row::new(headers.iter().map(|h| h.to_string()).collect::<Vec<_>>()).style(Style::new().add_modifier(Modifier::BOLD).fg(accent(a))))
        .block(block(format!("{title} ({total})"), a))
        .column_spacing(1);
    f.render_widget(t, area);
}

/// Colour of one list cell: first column in the accent colour, states green/yellow/red, percentages by load level.
fn cell_style(a: &App, col: usize, v: &str) -> Style {
    let t = v.trim();
    let lower = t.to_lowercase();
    let word = lower.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
    if let Some(p) = t.strip_suffix('%').and_then(|x| x.trim().parse::<f32>().ok()) {
        return Style::new().fg(level_color(a, p));
    }
    match word {
        "active" | "running" | "enabled" | "ok" | "good" | "passed" | "healthy" | "established" | "listen" | "yes" | "on" => Style::new().fg(Color::Green),
        "failed" | "dead" | "critical" | "bad" | "error" | "failing" => Style::new().fg(Color::Red),
        "inactive" | "disabled" | "warning" | "degraded" | "exposed" | "public" | "unsaved" | "no" | "off" | "masked" => Style::new().fg(Color::Yellow),
        _ if col == 0 && !t.is_empty() => Style::new().fg(accent(a)),
        _ => Style::new(),
    }
}

fn page_title(a: &App, page: usize, extra: &str) -> String {
    let mut t = PAGES[page].to_string();
    if !a.filter[page].is_empty() {
        t += &format!(" — filter “{}”", a.filter[page]);
    }
    if a.loading(page) {
        t += " — loading…";
    }
    if !extra.is_empty() {
        t += " — ";
        t += extra;
    }
    t
}

// ───────────── summary ─────────────

fn summary(f: &mut Frame, area: Rect, a: &App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(7), Constraint::Length(7), Constraint::Min(5), Constraint::Length(3)]).split(area);
    let top = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(50), Constraint::Percentage(50)]).split(v[0]);
    load_chart(f, top[0], format!("CPU {:.0}% — {} ({} logical)", a.cpu.overall, a.cpu_static.model, a.cpu_static.logical), &a.hist.cpu, a);
    let mp = if a.mem.total > 0 { a.mem.used as f32 / a.mem.total as f32 * 100.0 } else { 0.0 };
    load_chart(f, top[1], format!("Memory {} / {} ({:.0}%)", bytes(a.mem.used as f64), bytes(a.mem.total as f64), mp), &a.hist.mem, a);
    let mid = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(34), Constraint::Percentage(33), Constraint::Percentage(33)]).split(v[1]);
    let dr: f64 = a.disks.iter().map(|d| d.read_rate).sum();
    let dw: f64 = a.disks.iter().map(|d| d.write_rate).sum();
    load_chart(f, mid[0], format!("Disk {:.0}% R {} W {}", a.hist.disk.back().copied().unwrap_or(0), rate(dr), rate(dw)), &a.hist.disk, a);
    let (rx, tx) = a.nets.iter().filter(|n| n.name != "lo").fold((0.0, 0.0), |s, n| (s.0 + n.rx_rate, s.1 + n.tx_rate));
    let pal = Palette::of(a);
    Chart::new(Kind::NetRate, block(format!("Network ↓ {} ↑ {}", net_rate(rx), net_rate(tx)), a)).history("↓", &a.hist.rx, 1.0, Some(pal.rx)).history("↑", &a.hist.tx, 1.0, Some(pal.tx)).render(f, mid[1], a);
    let gt = match a.gpu_now.first() {
        Some(g) => format!("GPU {:.0}% {}", g.util.unwrap_or(0.0), g.temp.map(|t| a.s.temp(t as f64)).unwrap_or_default()),
        None => "GPU (none detected)".into(),
    };
    load_chart(f, mid[2], gt, &a.hist.gpu, a);
    // top processes + system pressure
    let bot = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Min(30), Constraint::Length(36)]).split(v[2]);
    let mut top5: Vec<&Proc> = a.procs().iter().collect();
    top5.sort_by(|x, y| y.cpu.partial_cmp(&x.cpu).unwrap_or(std::cmp::Ordering::Equal));
    let rows: Vec<Row> = top5
        .iter()
        .take(bot[0].height.saturating_sub(3) as usize)
        .map(|p| Row::new(vec![p.name.clone(), p.pid.to_string(), format!("{:.1}%", p.cpu), bytes(p.rss as f64)]))
        .collect();
    f.render_widget(
        Table::new(rows, [Constraint::Min(12), Constraint::Length(8), Constraint::Length(8), Constraint::Length(10)])
            .header(Row::new(["Top processes", "PID", "CPU", "Memory"]).style(Style::new().add_modifier(Modifier::BOLD)))
            .block(block("Top processes by CPU", a)),
        bot[0],
    );
    let pressure = a.cpu.overall.max((a.mem.psi_some10 * 5.0).min(100.0)).max(a.disks.iter().map(|d| d.active_pct).fold(0.0, f32::max));
    let lines = vec![
        Line::from(format!("System pressure {:>5.1}%", pressure)),
        Line::from(charts::meter(a, pressure as f64, 30, None)),
        Line::from(""),
        line("Memory stall (PSI)", format!("{:.2}%", a.mem.psi_some10)),
        line("Swap in use", bytes(a.mem.swap_used as f64)),
        line("Kernel CPU", format!("{:.1}%", a.cpu.kernel)),
    ];
    f.render_widget(Paragraph::new(lines).block(block("Whole machine", a)), bot[1]);
    let (l1, l5, l15, tasks) = load_avg();
    let foot = format!(
        " Uptime {}   Load {l1:.2} {l5:.2} {l15:.2}   Tasks {tasks}   Processes {}   Threads {}   Services {}   Sessions {}",
        uptime_str(uptime_secs()),
        a.procs().len(),
        a.procs().iter().map(|p| p.threads as u64).sum::<u64>(),
        if a.services.is_empty() { "—".into() } else { format!("{} running", a.services.iter().filter(|s| s.sub == "running").count()) },
        a.sessions.len()
    );
    f.render_widget(Paragraph::new(foot).block(block("System", a)), v[3]);
}

// ───────────── processes ─────────────

fn processes(f: &mut Frame, area: Rect, a: &mut App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(5), Constraint::Length(4)]).split(area);
    let view = a.fix_selection();
    let cur = view.iter().position(|(_, i)| a.plist[*i].pid == a.proc_sel).unwrap_or(0);
    let gpu = a.gpu_by_pid();
    let parents: std::collections::HashSet<i32> = a.plist.iter().map(|p| p.ppid).collect();
    let build = |n: usize| -> Vec<String> {
        let (d, i) = &view[n];
        let p = &a.plist[*i];
        let mark = if a.s.process_tree && a.filter[P_PROCESSES].is_empty() {
            let m = if parents.contains(&p.pid) { if a.collapsed.contains(&p.pid) { "▸ " } else { "▾ " } } else { "  " };
            format!("{}{m}", "  ".repeat((*d).min(12)))
        } else {
            String::new()
        };
        let mem = if a.proc_values || a.mem.total == 0 { bytes(p.rss as f64) } else { format!("{:.1}%", p.rss as f64 / a.mem.total as f64 * 100.0) };
        vec![
            format!("{mark}{}", p.name),
            p.pid.to_string(),
            format!("{:.1}%", p.cpu),
            mem,
            if p.read_rate > 0.0 { rate(p.read_rate) } else { "-".into() },
            if p.write_rate > 0.0 { rate(p.write_rate) } else { "-".into() },
            p.user.clone(),
            p.state_label().to_string(),
            p.threads.to_string(),
            gpu.get(&(p.pid as u32)).and_then(|g| g.0).map(|v| format!("{v:.0}%")).unwrap_or_else(|| "-".into()),
            gpu.get(&(p.pid as u32)).and_then(|g| g.1).map(|v| bytes(v as f64)).unwrap_or_else(|| "-".into()),
        ]
    };
    let arrow = if a.s.sort_desc { "▼" } else { "▲" };
    let heads: Vec<String> = PROC_COLS.iter().enumerate().map(|(i, c)| if i == a.s.sort_col && !(a.s.process_tree && a.filter[P_PROCESSES].is_empty()) { format!("{c} {arrow}") } else { c.to_string() }).collect();
    let hs: Vec<&str> = heads.iter().map(|s| s.as_str()).collect();
    let extra = format!("{} total CPU {:.0}%{}", a.procs().len(), a.cpu.overall, if a.s.process_tree { " — tree" } else { "" });
    let title = page_title(a, P_PROCESSES, &extra);
    let mut off = a.offset[P_PROCESSES];
    table_lazy(
        f,
        v[0],
        title,
        &hs,
        &[Constraint::Min(14), Constraint::Length(7), Constraint::Length(7), Constraint::Length(9), Constraint::Length(10), Constraint::Length(10), Constraint::Length(9), Constraint::Length(9), Constraint::Length(7), Constraint::Length(5), Constraint::Length(9)],
        view.len(),
        build,
        cur,
        &mut off,
        a,
    );
    a.offset[P_PROCESSES] = off;
    let det = match a.selected_proc() {
        Some(p) => vec![
            Line::from(format!("PID {}  PPID {}  nice {}  {}  {}", p.pid, p.ppid, p.nice, p.user, p.state_label())),
            Line::from(format!("{}", if p.cmdline.is_empty() { format!("[{}]", p.name) } else { p.cmdline.clone() })),
        ],
        None => vec![Line::from("No process selected")],
    };
    f.render_widget(Paragraph::new(det).wrap(Wrap { trim: true }).block(block("Selection", a)), v[1]);
}

// ───────────── performance ─────────────

enum Dev {
    Cpu,
    Mem,
    Disk(Option<usize>),
    Net(Option<usize>),
    Gpu(Option<usize>),
}

fn dev_kinds(a: &App) -> Vec<Dev> {
    let mut v = vec![Dev::Cpu, Dev::Mem];
    if a.s.combined_disks {
        v.push(Dev::Disk(None));
    } else {
        v.extend((0..a.disks.len()).map(|i| Dev::Disk(Some(i))));
    }
    let nets: Vec<usize> = a.nets.iter().enumerate().filter(|(_, n)| n.name != "lo").map(|(i, _)| i).collect();
    if a.s.combined_network {
        v.push(Dev::Net(None));
    } else {
        v.extend(nets.into_iter().map(|i| Dev::Net(Some(i))));
    }
    if a.s.combined_gpus && a.gpu_now.len() > 1 {
        v.push(Dev::Gpu(None));
    } else {
        v.extend((0..a.gpu_now.len()).map(|i| Dev::Gpu(Some(i))));
    }
    v
}

fn performance(f: &mut Frame, area: Rect, a: &mut App) {
    let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(24), Constraint::Min(20)]).split(area);
    let devs = a.perf_devices();
    a.perf_dev = a.perf_dev.min(devs.len().saturating_sub(1));
    let items: Vec<Line> = devs
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let (val, p) = match dev_kinds(a).get(i) {
                Some(Dev::Cpu) => (format!("{:.0}%", a.cpu.overall), a.cpu.overall),
                Some(Dev::Mem) => (format!("{:.0}%", if a.mem.total > 0 { a.mem.used as f32 / a.mem.total as f32 * 100.0 } else { 0.0 }), if a.mem.total > 0 { a.mem.used as f32 / a.mem.total as f32 * 100.0 } else { 0.0 }),
                Some(Dev::Disk(Some(d))) => (format!("{:.0}%", a.disks[*d].active_pct), a.disks[*d].active_pct),
                Some(Dev::Gpu(Some(g))) => (format!("{:.0}%", a.gpu_now[*g].util.unwrap_or(0.0)), a.gpu_now[*g].util.unwrap_or(0.0)),
                _ => (String::new(), 0.0),
            };
            let st = if i == a.perf_dev { Style::new().fg(Color::Black).bg(accent(a)) } else { Style::new().fg(level_color(a, p)) };
            Line::from(Span::styled(format!(" {n:<16}{val:>4}"), st))
        })
        .collect();
    f.render_widget(Paragraph::new(items).block(block("Performance", a)), cols[0]);
    let c = cols[1];
    let kinds = dev_kinds(a);
    match kinds.get(a.perf_dev) {
        Some(Dev::Cpu) | None => perf_cpu(f, c, a),
        Some(Dev::Mem) => perf_mem(f, c, a),
        Some(Dev::Disk(i)) => perf_disk(f, c, a, *i),
        Some(Dev::Net(i)) => perf_net(f, c, a, *i),
        Some(Dev::Gpu(i)) => perf_gpu(f, c, a, *i),
    }
}

fn perf_cpu(f: &mut Frame, c: Rect, a: &App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(8), Constraint::Length(10)]).split(c);
    match a.cpu_graph {
        CpuGraph::Overall => {
            let mut t = format!("CPU — {}", a.cpu_static.model);
            if a.show_kernel {
                t += &format!(" (kernel {:.0}%)", a.cpu.kernel);
            }
            load_chart(f, v[0], t, &a.hist.cpu, a);
        }
        CpuGraph::Logical => {
            let n = a.cpu.per.len();
            let half = (n + 1) / 2;
            let mut l: Vec<Line> = Vec::new();
            let w = (v[0].width.saturating_sub(4) / 2).saturating_sub(18) as usize;
            for i in 0..half {
                let mut spans = Vec::new();
                for j in [i, i + half] {
                    if j < n {
                        let p = a.cpu.per[j];
                        let e = if a.cpu_static.efficiency.get(j).copied().unwrap_or(false) { "E" } else { "P" };
                        spans.push(Span::raw(format!("{j:>2}{e} ")));
                        spans.extend(charts::meter(a, p as f64, w.max(4), None));
                        spans.push(Span::raw(format!(" {:>4.0}% {:>4.0}M  ", p, a.freqs.get(j).copied().unwrap_or(0.0))));
                    }
                }
                l.push(Line::from(spans));
            }
            f.render_widget(Paragraph::new(l).block(block("% Utilization by logical processor", a)), v[0]);
        }
        CpuGraph::Classes => {
            let (mut pc, mut pn, mut ec, mut en) = (0.0, 0, 0.0, 0);
            for (i, p) in a.cpu.per.iter().enumerate() {
                if a.cpu_static.efficiency.get(i).copied().unwrap_or(false) {
                    ec += p;
                    en += 1;
                } else {
                    pc += p;
                    pn += 1;
                }
            }
            let (pa, ea) = (if pn > 0 { pc / pn as f32 } else { 0.0 }, if en > 0 { ec / en as f32 } else { 0.0 });
            let l = vec![
                Line::from(format!("Performance cores ({pn})  {pa:>5.1}%")),
                Line::from(charts::meter(a, pa as f64, 50, None)),
                Line::from(""),
                Line::from(if en > 0 { format!("Efficiency cores ({en})  {ea:>5.1}%") } else { "Efficiency cores: none (this CPU is not hybrid)".to_string() }),
                Line::from(charts::meter(a, ea as f64, 50, None)),
            ];
            f.render_widget(Paragraph::new(l).block(block("% Utilization by processor class", a)), v[0]);
        }
    }
    let avg = if a.freqs.is_empty() { 0.0 } else { a.freqs.iter().sum::<f64>() / a.freqs.len() as f64 };
    let (l1, _, _, _) = load_avg();
    let st = &a.cpu_static;
    let lines = vec![
        line("Utilization", format!("{:.1}%   kernel {:.1}%", a.cpu.overall, a.cpu.kernel)),
        line("Speed (avg / base)", format!("{avg:.0} MHz / {}", st.base_mhz.map(|m| format!("{m:.0} MHz")).unwrap_or_else(|| "n/a".into()))),
        line("Processes / threads", format!("{} / {}", a.procs().len(), a.procs().iter().map(|p| p.threads as u64).sum::<u64>())),
        line("Up time", uptime_str(uptime_secs())),
        line("Cores / logical / sockets", format!("{} / {} / {}", st.physical, st.logical, st.sockets)),
        line("Caches", st.caches.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join("  ")),
        line("Governor / driver", format!("{} / {}", st.governor, st.driver)),
        line("Virtualization", st.virt.clone()),
        line("Load (1 min)", format!("{l1:.2}")),
    ];
    f.render_widget(Paragraph::new(lines).block(block("CPU details  (g: graph mode, K: kernel times)", a)), v[1]);
}

fn perf_mem(f: &mut Frame, c: Rect, a: &App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(6), Constraint::Length(5), Constraint::Length(12)]).split(c);
    let m = &a.mem;
    load_chart(f, v[0], format!("Memory in use — {} of {} ({:.0}%)", bytes(m.used as f64), bytes(m.total as f64), m.used as f64 / m.total.max(1) as f64 * 100.0), &a.hist.mem, a);
    let tot = m.total.max(1) as f64;
    let pct = |x: u64| x as f64 / tot * 100.0;
    let pal = Palette::of(a);
    let row = |p: f64, hue, text: String| {
        let mut s = charts::meter(a, p, 40, Some(hue));
        s.push(Span::raw(format!(" {text}")));
        Line::from(s)
    };
    let comp = vec![
        row(pct(m.used.saturating_sub(m.shared)), pal.used, format!("used {}", bytes(m.used as f64))),
        row(pct(m.cached + m.buffers), pal.cached, format!("cached+buffers {}", bytes((m.cached + m.buffers) as f64))),
        row(pct(m.available), pal.free, format!("available {}", bytes(m.available as f64))),
    ];
    f.render_widget(Paragraph::new(comp).block(block("Composition", a)), v[1]);
    let lines = vec![
        line("Physical memory", bytes(m.total as f64)),
        line("In use", bytes(m.used as f64)),
        line("Cached", bytes(m.cached as f64)),
        line("Buffers", bytes(m.buffers as f64)),
        line("Shared", bytes(m.shared as f64)),
        line("Kernel slab", bytes(m.slab as f64)),
        line("Swap in use / total", format!("{} / {}", bytes(m.swap_used as f64), bytes(m.swap_total as f64))),
        line("Committed / limit", format!("{} / {}", bytes(m.committed as f64), bytes(m.commit_limit as f64))),
        line("Memory pressure (PSI some 10s)", format!("{:.2}%", m.psi_some10)),
        line("Page ins / outs (since boot)", format!("{} / {}", bytes(m.page_in_kb as f64 * 1024.0), bytes(m.page_out_kb as f64 * 1024.0))),
    ];
    f.render_widget(Paragraph::new(lines).block(block("Memory details", a)), v[2]);
}

fn perf_disk(f: &mut Frame, c: Rect, a: &App, i: Option<usize>) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(6), Constraint::Min(6), Constraint::Length(12)]).split(c);
    let devs: Vec<&DiskStat> = match i {
        Some(i) => a.disks.get(i).into_iter().collect(),
        None => a.disks.iter().collect(),
    };
    let key = |p: &str| match i {
        Some(i) => a.disks.get(i).map(|d| format!("{p}:{}", d.name)).unwrap_or_default(),
        None => String::new(),
    };
    let empty = VecDeque::new();
    let active = if i.is_some() { a.dh.get(&key("disk")).unwrap_or(&empty) } else { &a.hist.disk };
    let now = active.back().copied().unwrap_or(0);
    load_chart(f, v[0], format!("Active time {now}%{}", if i.is_none() { " (busiest disk)" } else { "" }), active, a);
    let (rr, ww): (f64, f64) = (devs.iter().map(|d| d.read_rate).sum(), devs.iter().map(|d| d.write_rate).sum());
    let tp = |p: &str| sum_hist(devs.iter().filter_map(|d| a.dh.get(&format!("{p}:{}", d.name))));
    let pal = Palette::of(a);
    Chart::new(Kind::Rate, block(format!("Throughput — read {}   write {}", rate(rr), rate(ww)), a)).series("read", tp("dr"), Some(pal.read)).series("write", tp("dw"), Some(pal.write)).render(f, v[1], a);
    let mut lines = Vec::new();
    for d in devs {
        lines.push(line(&format!("{} {}", d.name, d.model.trim()), format!("{}{}", bytes(d.size as f64), if d.system { "  [system disk]" } else { "" })));
        lines.push(line("  Type / scheduler", format!("{} / {}", if d.rotational { "Rotational" } else { "Solid state" }, d.scheduler)));
        lines.push(line("  Active time / response", format!("{:.0}% / {:.1} ms", d.active_pct, d.resp_ms)));
        lines.push(line("  Read rate / total", format!("{} / {}", rate(d.read_rate), bytes(d.total_read as f64))));
        lines.push(line("  Write rate / total", format!("{} / {}", rate(d.write_rate), bytes(d.total_written as f64))));
    }
    f.render_widget(Paragraph::new(lines).block(block("Disk details", a)), v[2]);
}

fn perf_net(f: &mut Frame, c: Rect, a: &App, i: Option<usize>) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Percentage(35), Constraint::Percentage(35), Constraint::Min(8)]).split(c);
    let empty = VecDeque::new();
    let sel: Vec<&NetStat> = match i {
        Some(i) => a.nets.get(i).into_iter().collect(),
        None => a.nets.iter().filter(|n| n.name != "lo").collect(),
    };
    let (rx, tx): (f64, f64) = (sel.iter().map(|n| n.rx_rate).sum(), sel.iter().map(|n| n.tx_rate).sum());
    let (hr, ht) = match i.and_then(|i| a.nets.get(i)) {
        Some(n) => (a.dh.get(&format!("rx:{}", n.name)).unwrap_or(&empty), a.dh.get(&format!("tx:{}", n.name)).unwrap_or(&empty)),
        None => (&a.hist.rx, &a.hist.tx),
    };
    let pal = Palette::of(a);
    Chart::new(Kind::NetRate, block(format!("Receive {}", net_rate(rx)), a)).history("receive", hr, 1.0, Some(pal.rx)).render(f, v[0], a);
    Chart::new(Kind::NetRate, block(format!("Send {}", net_rate(tx)), a)).history("send", ht, 1.0, Some(pal.tx)).render(f, v[1], a);
    let mut l = Vec::new();
    for n in sel {
        l.push(line(&format!("{}{}", n.name, if n.up { "" } else { " (down)" }), if n.wireless { "Wi-Fi".into() } else { "Ethernet / other".into() }));
        if let Some(ssid) = &n.ssid {
            l.push(line("  Network name (SSID)", ssid.clone()));
        }
        l.push(line("  Hardware address", n.mac.clone()));
        l.push(line("  IPv4 address", n.ipv4.join(", ")));
        l.push(line("  IPv6 address", n.ipv6.join(", ")));
        l.push(line("  Link speed", n.link_mbps.map(|m| format!("{m} Mb/s")).unwrap_or_else(|| "n/a".into())));
        l.push(line("  Total received / sent", format!("{} / {}", bytes(n.rx_total as f64), bytes(n.tx_total as f64))));
    }
    f.render_widget(Paragraph::new(l).block(block("Network details", a)), v[2]);
}

/// Colour of a GPU runtime in the VRAM bar and its legend.
fn runtime_color(r: &str) -> Color {
    match r {
        "CUDA" => Color::Green,
        "HIP" => Color::Red,
        "ggml" => Color::Magenta,
        "ONNX" => Color::Blue,
        "OpenCL" => Color::Yellow,
        "Level Zero" => Color::LightBlue,
        "Vulkan" => Color::Cyan,
        "OpenGL" => Color::LightYellow,
        "Video" => Color::LightMagenta,
        _ => Color::Gray,
    }
}

/// VRAM bar split in coloured portions, one per runtime (same proportions as the "By runtime" table).
/// What the processes do not account for is drawn in dark gray, free memory as a dim track.
fn vram_bar(f: &mut Frame, area: Rect, a: &App, label: String, used: u64, total: u64, groups: &[(&str, usize, u64, u64, f32)]) {
    let blk = block(format!("VRAM {label}"), a);
    let inner = blk.inner(area);
    f.render_widget(blk, area);
    let w = inner.width as usize;
    if w == 0 || inner.height == 0 {
        return;
    }
    let track = if a.s.light_theme { Color::Rgb(210, 210, 210) } else { Color::Rgb(70, 70, 70) };
    let mut parts: Vec<(String, u64, Color)> = groups.iter().filter(|g| g.2 > 0).map(|g| (g.0.to_string(), g.2, runtime_color(g.0))).collect();
    let attributed: u64 = parts.iter().map(|p| p.1).sum();
    if used > attributed {
        parts.push(("other".into(), used - attributed, Color::DarkGray));
    }
    // cumulative rounding so the segments always add up to the used part of the bar
    let mut spans = Vec::new();
    let (mut acc, mut drawn) = (0u64, 0usize);
    for (_, bytes_, c) in &parts {
        acc += bytes_;
        let end = ((acc.min(total) as f64 / total as f64) * w as f64).round() as usize;
        if end > drawn {
            spans.push(Span::styled("█".repeat(end - drawn), Style::new().fg(*c)));
            drawn = end;
        }
    }
    spans.push(Span::styled("░".repeat(w.saturating_sub(drawn)), Style::new().fg(track)));
    f.render_widget(Paragraph::new(Line::from(spans)), Rect { height: 1, ..inner });
    if inner.height > 1 {
        let mut leg = Vec::new();
        for (n, b, c) in &parts {
            leg.push(Span::styled("■ ", Style::new().fg(*c)));
            leg.push(Span::raw(format!("{n} {} ({:.0}%)  ", bytes(*b as f64), *b as f64 / total as f64 * 100.0)));
        }
        f.render_widget(Paragraph::new(Line::from(leg)), Rect { y: inner.y + 1, height: 1, ..inner });
    }
}

type RtGroup<'a> = (&'a str, usize, u64, u64, f32);

/// Sum of the values that exist; `None` when no GPU reports the value.
fn sum_opt<T: Copy + std::iter::Sum<T>>(v: impl Iterator<Item = Option<T>>) -> Option<T> {
    let l: Vec<T> = v.flatten().collect();
    if l.is_empty() { None } else { Some(l.into_iter().sum()) }
}

fn max_opt(v: impl Iterator<Item = Option<f32>>) -> Option<f32> {
    v.flatten().fold(None, |m, x| Some(m.map_or(x, |m: f32| m.max(x))))
}

/// All GPUs as one device: memory, power and limits are summed, temperature and load take the busiest card.
fn gpu_aggregate(gpus: &[GpuStat]) -> GpuStat {
    let mut drivers: Vec<&str> = gpus.iter().map(|g| g.driver.as_str()).filter(|d| !d.is_empty()).collect();
    drivers.dedup();
    GpuStat {
        name: format!("All GPUs ({})", gpus.len()),
        vendor: "mixed".into(),
        driver: drivers.join(" + "),
        util: max_opt(gpus.iter().map(|g| g.util)),
        mem_used: sum_opt(gpus.iter().map(|g| g.mem_used)),
        mem_total: sum_opt(gpus.iter().map(|g| g.mem_total)),
        gtt_used: sum_opt(gpus.iter().map(|g| g.gtt_used)),
        gtt_total: sum_opt(gpus.iter().map(|g| g.gtt_total)),
        vis_vram_used: sum_opt(gpus.iter().map(|g| g.vis_vram_used)),
        vis_vram_total: sum_opt(gpus.iter().map(|g| g.vis_vram_total)),
        power: sum_opt(gpus.iter().map(|g| g.power)),
        power_limit: sum_opt(gpus.iter().map(|g| g.power_limit)),
        temp: max_opt(gpus.iter().map(|g| g.temp)),
        enc: max_opt(gpus.iter().map(|g| g.enc)),
        dec: max_opt(gpus.iter().map(|g| g.dec)),
        ..Default::default()
    }
}

/// Element-wise weighted sum of percentage histories, aligned on their newest sample.
fn wsum_hist(hs: &[(&VecDeque<u64>, f64)]) -> Vec<f64> {
    let n = hs.iter().map(|h| h.0.len()).max().unwrap_or(0);
    let mut out = vec![0.0; n];
    for (h, w) in hs {
        let off = n - h.len();
        for (i, &x) in h.iter().enumerate() {
            out[off + i] += x as f64 * w;
        }
    }
    out
}

fn gpu_util_chart(f: &mut Frame, area: Rect, a: &App, idx: usize, g: &GpuStat, combined: bool) {
    let empty = VecDeque::new();
    if combined {
        // one line per GPU
        let pal = Palette::of(a);
        let hues = [pal.read, pal.write, pal.rx, pal.tx];
        let title: String = std::iter::once("GPU utilization —".to_string()).chain(a.gpu_now.iter().enumerate().map(|(k, o)| format!(" GPU {k} {:.0}%", o.util.unwrap_or(0.0)))).collect();
        let mut c = Chart::new(Kind::Percent, block(title, a));
        for k in 0..a.gpu_now.len() {
            c = c.history(format!("GPU {k}"), a.dh.get(&format!("gpu:{k}")).unwrap_or(&empty), 1.0, Some(hues[k % hues.len()]));
        }
        c.render(f, area, a);
        return;
    }
    load_chart(f, area, format!("{} — utilization {:.0}%", g.name, g.util.unwrap_or(0.0)), a.dh.get(&format!("gpu:{idx}")).unwrap_or(&empty), a);
}

fn gpu_mem_chart(f: &mut Frame, area: Rect, a: &App, idx: usize, combined: bool) {
    let empty = VecDeque::new();
    if combined {
        // percentage of the summed memory of all GPUs: each card weighted by its share of the total
        let total: f64 = a.gpu_now.iter().map(|g| g.mem_total.unwrap_or(0) as f64).sum();
        if total > 0.0 {
            let hs: Vec<(&VecDeque<u64>, f64)> = a.gpu_now.iter().enumerate().map(|(k, g)| (a.dh.get(&format!("gmem:{k}")).unwrap_or(&empty), g.mem_total.unwrap_or(0) as f64 / total)).collect();
            let v = wsum_hist(&hs);
            let now = v.last().copied().unwrap_or(0.0);
            Chart::new(Kind::Percent, block(format!("GPU memory in use {now:.0}% (all GPUs)"), a)).series("", v, None).render(f, area, a);
            return;
        }
    }
    let gm = a.dh.get(&format!("gmem:{idx}")).unwrap_or(&empty);
    load_chart(f, area, format!("GPU memory in use {}%", gm.back().copied().unwrap_or(0)), gm, a);
}

/// Memory bars that exist for this GPU: dedicated VRAM and, when reported, shared memory (GTT).
fn gpu_bar_list(g: &GpuStat) -> Vec<(&'static str, Option<u64>, Option<u64>)> {
    [("VRAM", g.mem_used, g.mem_total), ("Shared (GTT)", g.gtt_used, g.gtt_total)].into_iter().filter(|b| b.2.is_some()).collect()
}

/// Rows needed by the bars when stacked vertically (VRAM has a legend row).
fn gpu_bars_height(g: &GpuStat) -> u16 {
    match gpu_bar_list(g).len() {
        0 => 3,
        n => 4 + 3 * (n as u16 - 1),
    }
}

fn gpu_bars(f: &mut Frame, area: Rect, a: &App, g: &GpuStat, groups: &[RtGroup], horizontal: bool) {
    let bars = gpu_bar_list(g);
    if bars.is_empty() {
        f.render_widget(Paragraph::new("VRAM usage not reported by this driver").block(block("VRAM", a)), area);
        return;
    }
    let cons: Vec<Constraint> = if horizontal { vec![Constraint::Ratio(1, bars.len() as u32); bars.len()] } else { bars.iter().enumerate().map(|(k, _)| Constraint::Length(if k == 0 { 4 } else { 3 })).collect() };
    let cols = Layout::default().direction(if horizontal { Direction::Horizontal } else { Direction::Vertical }).constraints(cons).split(area);
    for (k, (name, u, t)) in bars.iter().enumerate() {
        let r = match (u, t) { (Some(u), Some(t)) if *t > 0 => *u as f64 / *t as f64, _ => 0.0 };
        let label = format!("{} / {}  {:.0}%", u.map(|x| bytes(x as f64)).unwrap_or_else(|| "n/a".into()), t.map(|x| bytes(x as f64)).unwrap_or_else(|| "n/a".into()), r * 100.0);
        if *name == "VRAM" && t.unwrap_or(0) > 0 {
            vram_bar(f, cols[k], a, label, u.unwrap_or(0), t.unwrap_or(1), groups);
        } else {
            charts::gauge(f, cols[k], a, r, label, block(*name, a), None);
        }
    }
}

/// Details panel: only the values the driver actually reports (memory totals are in the bars).
fn gpu_detail_lines(a: &App, g: &GpuStat, combined: bool) -> Vec<Line<'static>> {
    let fm = |x: Option<f32>, u: &str| x.map(|v| format!("{v:.0} {u}"));
    let pair = |x: Option<f32>, y: Option<f32>, u: &str| if x.is_none() && y.is_none() { None } else { Some(format!("{} / {}", fm(x, u).unwrap_or_else(|| "n/a".into()), fm(y, u).unwrap_or_else(|| "n/a".into()))) };
    let mb = |x: Option<u64>, t: Option<u64>| if x.is_none() && t.is_none() { None } else { Some(format!("{} / {}", x.map(|v| bytes(v as f64)).unwrap_or_else(|| "n/a".into()), t.map(|v| bytes(v as f64)).unwrap_or_else(|| "n/a".into()))) };
    let mut l = vec![if combined { line("Drivers", g.driver.clone()) } else { line("Driver / PCI", format!("{} / {}", g.driver, g.pci)) }];
    let mut add = |label: &str, v: Option<String>| if let Some(v) = v { l.push(line(label, v)) };
    add("CPU-visible VRAM", mb(g.vis_vram_used, g.vis_vram_total));
    add("Memory controller", fm(g.mem_busy, "%"));
    add("Graphics clock / max", pair(g.clock_mhz, g.clock_max_mhz, "MHz"));
    add("Memory clock / max", pair(g.mem_clock_mhz, g.mem_clock_max_mhz, "MHz"));
    add(if combined { "Total power / limit" } else { "Power draw / limit" }, pair(g.power, g.power_limit, "W"));
    add(if combined { "Hottest GPU" } else { "Temperature" }, g.temp.map(|t| a.s.temp(t as f64)));
    add("Video encode / decode", pair(g.enc, g.dec, "%"));
    if g.vendor == "NVIDIA" {
        add("State / PCIe link", Some(format!("{} · {}", g.pstate.clone().unwrap_or_else(|| "n/a".into()), g.pcie.clone().unwrap_or_else(|| "n/a".into()))));
        add("Throttle reasons", g.throttle.clone());
    }
    if combined {
        // one summary line per card
        let m = |x: Option<u64>| x.map(|v| bytes(v as f64)).unwrap_or_else(|| "n/a".into());
        for (k, o) in a.gpu_now.iter().enumerate() {
            let t = o.temp.map(|t| format!("  {}", a.s.temp(t as f64))).unwrap_or_default();
            let w = o.power.map(|w| format!("  {w:.0} W")).unwrap_or_default();
            l.push(line(&format!("GPU {k} {}", o.vendor), format!("{:.0}%  {}/{}{t}{w}", o.util.unwrap_or(0.0), m(o.mem_used), m(o.mem_total))));
        }
    }
    l
}

fn gpu_details(f: &mut Frame, area: Rect, a: &App, l: Vec<Line<'static>>) {
    f.render_widget(Paragraph::new(l).block(block("GPU details", a)), area);
}

const ENGINE_PER_CLASS: usize = 4;

/// Rows of "By engine": per class the total load, then the busiest processes of that class.
fn gpu_engine_rows(mine: &[&crate::collect::gpuproc::GpuProc], per_class: usize) -> Vec<Vec<String>> {
    let mut erows: Vec<Vec<String>> = Vec::new();
    for (ci, cname) in crate::collect::gpuproc::ENGINE_CLASSES.iter().enumerate() {
        let mut act: Vec<(&crate::collect::gpuproc::GpuProc, f32)> = mine.iter().map(|p| (*p, p.class_loads()[ci])).filter(|x| x.1 >= 0.5).collect();
        act.sort_by(|x, y| y.1.total_cmp(&x.1));
        let total: f32 = if act.is_empty() { 0.0 } else { act.iter().map(|x| x.1).sum::<f32>().min(100.0) };
        erows.push(vec![cname.to_string(), if act.is_empty() { "idle".into() } else { format!("{} proc.", act.len()) }, format!("{total:.0}%")]);
        for (p, l) in act.iter().take(per_class) {
            erows.push(vec![String::new(), format!("  {} ({})", p.name, p.pid), format!("{l:.0}%")]);
        }
    }
    erows
}

/// Heights of the process table and of the two summary tables below it, each sized to its content.
fn gpu_table_heights(avail: u16, nprocs: usize, ngroups: usize, nengine: usize) -> (u16, u16) {
    let top = (nprocs as u16 + 3).clamp(5, (avail * 2 / 3).max(5));
    let bottom = (ngroups.max(nengine) as u16 + 3).max(6).min(avail.saturating_sub(top));
    (top, bottom)
}

/// Processes of this GPU, then "By runtime" and "By engine" side by side below.
fn gpu_tables(f: &mut Frame, area: Rect, a: &App, g: &GpuStat, mine: &[&crate::collect::gpuproc::GpuProc], groups: &[RtGroup], combined: bool) -> Rect {
    let mb = |x: Option<u64>| x.map(|v| bytes(v as f64)).unwrap_or_else(|| "n/a".into());
    let rows: Vec<Vec<String>> = mine
        .iter()
        .map(|p| {
            let eng = if p.engines.is_empty() { "n/a".to_string() } else { p.engines.iter().filter(|e| e.1 >= 0.5).map(|e| format!("{} {:.0}%", e.0, e.1)).collect::<Vec<_>>().join("  ") };
            // in the combined view the GPU is named in front of the runtime
            let rt = if combined {
                let pci = crate::collect::gpuproc::norm_pci(&p.pci);
                let k = a.gpu_now.iter().position(|o| crate::collect::gpuproc::norm_pci(&o.pci) == pci).map(|k| format!("{k} ")).unwrap_or_default();
                format!("{k}{}", p.runtime_label())
            } else {
                p.runtime_label()
            };
            vec![rt, p.pid.to_string(), p.name.clone(), mb(p.vram), mb(p.shared), p.busy().map(|b| format!("{b:.0}%")).unwrap_or_else(|| "n/a".into()), eng]
        })
        .collect();
    let total_vram = g.mem_total.unwrap_or(0).max(1);
    let grows: Vec<Vec<String>> = groups.iter().map(|g| vec![g.0.to_string(), g.1.to_string(), bytes(g.2 as f64), format!("{:.0}%", g.2 as f64 / total_vram as f64 * 100.0), bytes(g.3 as f64), format!("{:.0}%", g.4.min(100.0))]).collect();
    let erows = gpu_engine_rows(mine, ENGINE_PER_CLASS);
    let mut title = "GPU processes".to_string();
    if a.gpu_procs_now.restricted > 0 {
        title.push_str(&format!(" — {} not inspectable", a.gpu_procs_now.restricted));
    }
    let (top_h, bh) = gpu_table_heights(area.height, rows.len(), grows.len(), erows.len());
    let rs = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(top_h), Constraint::Length(bh), Constraint::Min(0)]).split(area);
    let bottom = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(52), Constraint::Percentage(48)]).split(rs[1]);
    let mut off = 0;
    if area.width >= 90 {
        table(f, rs[0], title, &[if combined { "GPU Runtime" } else { "Runtime" }, "PID", "Name", "Dedicated", "Shared", "GPU", "Engines"], &[Constraint::Length(if combined { 12 } else { 10 }), Constraint::Length(8), Constraint::Min(12), Constraint::Length(10), Constraint::Length(10), Constraint::Length(5), Constraint::Min(14)], rows, usize::MAX, &mut off, a);
    } else {
        // narrow: no PID column, shorter memory columns
        let rows: Vec<Vec<String>> = rows.into_iter().map(|mut r| { r.remove(1); r }).collect();
        table(f, rs[0], title, &["Runtime", "Name", "Dedic.", "Shared", "GPU", "Engines"], &[Constraint::Length(8), Constraint::Min(8), Constraint::Length(8), Constraint::Length(8), Constraint::Length(4), Constraint::Min(6)], rows, usize::MAX, &mut off, a);
    }
    if bh >= 4 {
        let mut off2 = 0;
        if area.width >= 80 {
            table(f, bottom[0], "By runtime".into(), &["Runtime", "Proc", "VRAM", "%VRAM", "Shared", "GPU"], &[Constraint::Length(10), Constraint::Length(4), Constraint::Length(8), Constraint::Length(5), Constraint::Min(7), Constraint::Length(4)], grows, usize::MAX, &mut off2, a);
            let mut off3 = 0;
            table(f, bottom[1], "By engine".into(), &["Engine", "Process", "Load"], &[Constraint::Length(8), Constraint::Min(16), Constraint::Length(5)], erows, usize::MAX, &mut off3, a);
        } else {
            // too narrow for two tables side by side: keep the runtime summary
            table(f, rs[1], "By runtime".into(), &["Runtime", "Proc", "VRAM", "%VRAM", "GPU"], &[Constraint::Length(10), Constraint::Length(4), Constraint::Length(9), Constraint::Length(6), Constraint::Min(4)], grows.into_iter().map(|mut r| { r.remove(4); r }).collect(), usize::MAX, &mut off2, a);
        }
    }
    rs[2]
}

/// GPU page. Wide terminals use two columns (all tables on the left, charts, bars and details in a fixed-width column on the right);
/// narrower ones put the charts side by side on top and stack the rest.
fn perf_gpu(f: &mut Frame, c: Rect, a: &App, i: Option<usize>) {
    if a.gpu_now.is_empty() {
        f.render_widget(Paragraph::new("No GPU telemetry available (nvidia-smi / amdgpu sysfs not found).").block(block("GPU", a)), c);
        return;
    }
    let idx = i.unwrap_or(0).min(a.gpu_now.len() - 1);
    // "All GPUs": every card counted together
    let combined = i.is_none() && a.gpu_now.len() > 1;
    let agg = gpu_aggregate(&a.gpu_now);
    let g = if combined { &agg } else { &a.gpu_now[idx] };
    // processes using this GPU (matched on the PCI address), classified by runtime then by dedicated memory
    let pci = crate::collect::gpuproc::norm_pci(&g.pci);
    let single = a.gpu_now.len() == 1;
    let mut mine: Vec<&crate::collect::gpuproc::GpuProc> = a.gpu_procs_now.procs.iter().filter(|p| combined || single || p.pci == pci).collect();
    mine.sort_by(|x, y| crate::collect::gpuproc::runtime_rank(x.runtime).cmp(&crate::collect::gpuproc::runtime_rank(y.runtime)).then(y.vram.unwrap_or(0).cmp(&x.vram.unwrap_or(0))));
    let mut groups: Vec<RtGroup> = Vec::new();
    let mut seen: std::collections::HashSet<(&str, u32)> = std::collections::HashSet::new();
    for p in &mine {
        let r = if p.runtime.is_empty() { "unknown" } else { p.runtime };
        let k = match groups.iter().position(|g| g.0 == r) { Some(k) => k, None => { groups.push((r, 0, 0, 0, 0.0)); groups.len() - 1 } };
        // a process using two GPUs counts once
        if seen.insert((r, p.pid)) {
            groups[k].1 += 1;
        }
        groups[k].2 += p.vram.unwrap_or(0);
        groups[k].3 += p.shared.unwrap_or(0);
        groups[k].4 += p.busy().unwrap_or(0.0);
    }
    if c.width >= 130 {
        let lw = (c.width / 3).clamp(54, 72);
        let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Min(60), Constraint::Length(lw)]).split(c);
        let bars_h = gpu_bars_height(g);
        // details take what they need; the utilization chart goes on top of the tables column when the tables leave room, else under the memory chart
        let dl = gpu_detail_lines(a, g, combined);
        let dh = (dl.len() as u16 + 2).min(cols[1].height / 3);
        let (th, bh) = gpu_table_heights(cols[0].height, mine.len(), groups.len(), gpu_engine_rows(&mine, ENGINE_PER_CLASS).len());
        let mem_right = cols[0].height.saturating_sub(th + bh) >= 7;
        let cons = if mem_right { vec![Constraint::Fill(1), Constraint::Length(bars_h), Constraint::Length(dh)] } else { vec![Constraint::Fill(2), Constraint::Fill(1), Constraint::Length(bars_h), Constraint::Length(dh)] };
        let side = Layout::default().direction(Direction::Vertical).constraints(cons).split(cols[1]);
        gpu_mem_chart(f, side[0], a, idx, combined);
        let k = if mem_right { 1 } else { 2 };
        if !mem_right {
            gpu_util_chart(f, side[1], a, idx, g, combined);
        }
        gpu_bars(f, side[k], a, g, &groups, false);
        gpu_details(f, side[k + 1], a, dl);
        if mem_right {
            // utilization history on top of the tables column, tables below
            let right = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(7), Constraint::Length(th + bh)]).split(cols[0]);
            gpu_util_chart(f, right[0], a, idx, g, combined);
            let _ = gpu_tables(f, right[1], a, g, &mine, &groups, combined);
        } else {
            let _ = gpu_tables(f, cols[0], a, g, &mine, &groups, combined);
        }
    } else {
        let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Percentage(24), Constraint::Length(4), Constraint::Min(8)]).split(c);
        let top = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(50), Constraint::Percentage(50)]).split(v[0]);
        gpu_util_chart(f, top[0], a, idx, g, combined);
        gpu_mem_chart(f, top[1], a, idx, combined);
        gpu_bars(f, v[1], a, g, &groups, true);
        if v[2].width >= 100 {
            let body = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(48), Constraint::Min(40)]).split(v[2]);
            gpu_details(f, body[0], a, gpu_detail_lines(a, g, combined));
            let _ = gpu_tables(f, body[1], a, g, &mine, &groups, combined);
        } else {
            let dl = gpu_detail_lines(a, g, combined);
            let dh = (dl.len() as u16 + 2).min(v[2].height / 2);
            let body = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(dh), Constraint::Min(8)]).split(v[2]);
            gpu_details(f, body[0], a, dl);
            let _ = gpu_tables(f, body[1], a, g, &mine, &groups, combined);
        }
    }
}

// ───────────── simple table pages ─────────────

fn app_history(f: &mut Frame, area: Rect, a: &mut App) {
    let rows: Vec<Vec<String>> = a.app_hist_view().iter().map(|(n, (cpu, r, w))| vec![n.to_string(), format!("{:.1} s", cpu), bytes(*r as f64), bytes(*w as f64)]).collect();
    let t = page_title(a, P_APPHIST, "cumulative since first run (persisted)");
    let mut off = a.offset[P_APPHIST];
    table(f, area, t, &["Name", "CPU time", "Disk read", "Disk write"], &[Constraint::Min(20), Constraint::Length(14), Constraint::Length(12), Constraint::Length(12)], rows, a.sel[P_APPHIST], &mut off, a);
    a.offset[P_APPHIST] = off;
}

fn startup(f: &mut Frame, area: Rect, a: &mut App) {
    let rows: Vec<Vec<String>> = a.startup_view().iter().map(|s| vec![s.name.clone(), if s.enabled { "Enabled".into() } else { "Disabled".into() }, s.origin.into(), s.command.clone()]).collect();
    let t = page_title(a, P_STARTUP, "XDG autostart entries");
    let mut off = a.offset[P_STARTUP];
    table(f, area, t, &["Name", "Status", "Origin", "Command"], &[Constraint::Min(22), Constraint::Length(9), Constraint::Length(8), Constraint::Min(30)], rows, a.sel[P_STARTUP], &mut off, a);
    a.offset[P_STARTUP] = off;
}

fn users(f: &mut Frame, area: Rect, a: &mut App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(5), Constraint::Length(8)]).split(area);
    let uv = a.users_view();
    let rows: Vec<Vec<String>> = uv.iter().map(|u| vec![u.1.clone(), u.0.to_string(), u.2.len().to_string(), u.3.to_string(), format!("{:.1}%", u.4), bytes(u.5 as f64)]).collect();
    let det: Vec<Line> = match uv.get(a.sel[P_USERS]) {
        Some(u) if !u.2.is_empty() => u.2.iter().map(|s| Line::from(format!("Session {}  seat {}  tty {}", s.id, s.seat, s.tty))).collect(),
        Some(_) => vec![Line::from("No login session (service account).")],
        None => vec![],
    };
    drop(uv);
    let t = page_title(a, P_USERS, "");
    let mut off = a.offset[P_USERS];
    table(f, v[0], t, &["User", "UID", "Sessions", "Processes", "CPU", "Memory"], &[Constraint::Min(16), Constraint::Length(7), Constraint::Length(9), Constraint::Length(10), Constraint::Length(8), Constraint::Length(10)], rows, a.sel[P_USERS], &mut off, a);
    a.offset[P_USERS] = off;
    f.render_widget(Paragraph::new(det).block(block("Sessions of the selected user", a)), v[1]);
}

fn services(f: &mut Frame, area: Rect, a: &mut App) {
    let sv = a.service_view();
    let rows: Vec<Vec<String>> = sv.iter().map(|s| vec![s.unit.clone(), s.active.clone(), s.sub.clone(), s.enabled.clone(), s.pid.map(|p| p.to_string()).unwrap_or_default(), s.description.clone()]).collect();
    drop(sv);
    let t = page_title(a, P_SERVICES, "systemd");
    let mut off = a.offset[P_SERVICES];
    table(f, area, t, &["Service", "Active", "Sub", "Enabled", "PID", "Description"], &[Constraint::Min(26), Constraint::Length(9), Constraint::Length(10), Constraint::Length(9), Constraint::Length(8), Constraint::Min(20)], rows, a.sel[P_SERVICES], &mut off, a);
    a.offset[P_SERVICES] = off;
}

fn power(f: &mut Frame, area: Rect, a: &mut App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(6), Constraint::Length(if a.restricted.is_empty() { 3 } else { 3 + a.restricted.len() as u16 })]).split(area);
    let rows: Vec<Vec<String>> = a
        .power_view()
        .iter()
        .map(|s| {
            let val = match s.unit {
                "°C" => a.s.temp(s.value),
                "MHz" | "RPM" => format!("{:.0} {}", s.value, s.unit),
                "%" => format!("{:.0} %", s.value),
                _ => format!("{:.2} {}", s.value, s.unit),
            };
            vec![s.group.to_string(), s.device.clone(), s.label.clone(), val]
        })
        .collect();
    let t = page_title(a, P_POWER, "power and frequency sensors");
    let mut off = a.offset[P_POWER];
    table(f, v[0], t, &["Group", "Device", "Sensor", "Value"], &[Constraint::Length(22), Constraint::Min(18), Constraint::Min(22), Constraint::Length(14)], rows, a.sel[P_POWER], &mut off, a);
    a.offset[P_POWER] = off;
    let mut l: Vec<Line> = Vec::new();
    if a.restricted.is_empty() {
        l.push(Line::from("All sensor sources are readable."));
    } else {
        for r in &a.restricted {
            l.push(Line::from(Span::styled(format!("Access needed: {r}"), Style::new().fg(Color::Yellow))));
        }
    }
    f.render_widget(Paragraph::new(l).block(block("Source access", a)), v[1]);
}

// ───────────── thermals ─────────────

/// Min, max and average of a temperature history (tenths of °C), in °C.
fn temp_stats(h: &VecDeque<u64>) -> Option<(f64, f64, f64)> {
    if h.is_empty() {
        return None;
    }
    let (mut lo, mut hi, mut sum) = (f64::MAX, f64::MIN, 0.0);
    for &v in h {
        let c = v as f64 / 10.0;
        lo = lo.min(c);
        hi = hi.max(c);
        sum += c;
    }
    Some((lo, hi, sum / h.len() as f64))
}

fn temp_hist<'a>(a: &'a App, t: &Thermal) -> &'a VecDeque<u64> {
    static EMPTY: VecDeque<u64> = VecDeque::new();
    a.dh.get(&t.key).unwrap_or(&EMPTY)
}

/// Temperature chart of one sensor (history in tenths of °C), in the chosen unit.
fn temp_chart(f: &mut Frame, area: Rect, a: &App, t: &Thermal, blk: Block<'static>) {
    Chart::new(Kind::Temp, blk).history(t.name.clone(), temp_hist(a, t), 0.1, None).render(f, area, a);
}

fn no_thermals(f: &mut Frame, area: Rect, a: &App, title: String) {
    f.render_widget(Paragraph::new("No temperature sensors found (hwmon, ACPI thermal zones, GPU telemetry).").block(block(title, a)), area);
}

fn thermals(f: &mut Frame, area: Rect, a: &mut App) {
    let ts = a.thermal_view();
    a.sel[P_THERMAL] = a.sel[P_THERMAL].min(ts.len().saturating_sub(1));
    let mode = if a.thermal_mode == ThermalMode::Grid { "dashboard" } else { "single sensor" };
    let hottest = ts.iter().max_by(|x, y| x.celsius.partial_cmp(&y.celsius).unwrap_or(std::cmp::Ordering::Equal)).map(|t| format!(" — hottest {} {}", t.name, a.s.temp(t.celsius))).unwrap_or_default();
    let title = page_title(a, P_THERMAL, &format!("{mode}{hottest}"));
    if ts.is_empty() {
        return no_thermals(f, area, a, title);
    }
    match a.thermal_mode {
        ThermalMode::Grid => thermal_grid(f, area, a, &ts, title),
        ThermalMode::Single => thermal_single(f, area, a, &ts, title),
    }
}

/// One graph tile per sensor, scrolled by whole rows to keep the selected tile in view.
fn thermal_grid(f: &mut Frame, area: Rect, a: &mut App, ts: &[Thermal], title: String) {
    let sel = a.sel[P_THERMAL];
    let outer = block(title, a).title_bottom(Line::from(format!(" {}/{} ", sel + 1, ts.len())).right_aligned());
    let inner = outer.inner(area);
    f.render_widget(outer, area);
    let cols = ((inner.width / 38) as usize).clamp(1, ts.len());
    let rows = ts.len().div_ceil(cols);
    let vis = ((inner.height / 7) as usize).clamp(1, rows);
    let off = &mut a.offset[P_THERMAL];
    let srow = sel / cols;
    if srow < *off {
        *off = srow;
    }
    if srow >= *off + vis {
        *off = srow + 1 - vis;
    }
    *off = (*off).min(rows - vis);
    let off = *off;
    let lines = Layout::default().direction(Direction::Vertical).constraints(vec![Constraint::Ratio(1, vis as u32); vis]).split(inner);
    for (r, rr) in lines.iter().enumerate() {
        let cells = Layout::default().direction(Direction::Horizontal).constraints(vec![Constraint::Ratio(1, cols as u32); cols]).split(*rr);
        for (c, cell) in cells.iter().enumerate() {
            let i = (off + r) * cols + c;
            let Some(t) = ts.get(i) else { break };
            let cur = format!(" {} ", a.s.temp(t.celsius));
            // shorten the name so the current reading always stays visible
            let room = (cell.width as usize).saturating_sub(cur.chars().count() + 5);
            let name = if t.name.chars().count() > room { format!("{}…", t.name.chars().take(room.saturating_sub(1)).collect::<String>()) } else { t.name.clone() };
            let now = Line::from(Span::styled(cur, Style::new().fg(level_color(a, t.celsius as f32)).add_modifier(Modifier::BOLD))).right_aligned();
            let mut b = Block::default().borders(Borders::ALL).title(format!(" {name} ")).title(now);
            if i == sel {
                b = b.border_type(BorderType::Thick).border_style(Style::new().fg(accent(a)).add_modifier(Modifier::BOLD));
            }
            temp_chart(f, *cell, a, t, b);
        }
    }
}

/// Sensor list on the left, the selected sensor's graph and statistics on the right.
fn thermal_single(f: &mut Frame, area: Rect, a: &mut App, ts: &[Thermal], title: String) {
    let w = ts.iter().map(|t| t.name.chars().count()).max().unwrap_or(0) as u16 + 13;
    let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(w.clamp(26, 50)), Constraint::Min(30)]).split(area);
    let sel = a.sel[P_THERMAL];
    let rows: Vec<Vec<String>> = ts.iter().map(|t| vec![t.name.clone(), a.s.temp(t.celsius)]).collect();
    let mut off = a.offset[P_THERMAL];
    table(f, cols[0], "Sensors".into(), &["Sensor", "Now"], &[Constraint::Min(14), Constraint::Length(7)], rows, sel, &mut off, a);
    a.offset[P_THERMAL] = off;
    let t = &ts[sel];
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(8), Constraint::Length(8)]).split(cols[1]);
    temp_chart(f, v[0], a, t, block(title, a));
    let h = temp_hist(a, t);
    let mut l = vec![line("Sensor", t.label.clone()), line("Device", t.device.clone()), line("Current", a.s.temp(t.celsius))];
    if let Some((lo, hi, avg)) = temp_stats(h) {
        l.push(line("Minimum / maximum", format!("{} / {}", a.s.temp(lo), a.s.temp(hi))));
        l.push(line("Average", a.s.temp(avg)));
    }
    l.push(line("Window", format!("{} samples, one every {} ms", h.len(), a.s.refresh_ms)));
    f.render_widget(Paragraph::new(l).block(block(format!("{}  (v: dashboard, f: full screen)", t.name), a)), v[1]);
}

fn thermal_fullscreen(f: &mut Frame, area: Rect, a: &mut App) {
    let ts = a.thermal_view();
    a.sel[P_THERMAL] = a.sel[P_THERMAL].min(ts.len().saturating_sub(1));
    let Some(t) = ts.get(a.sel[P_THERMAL]) else {
        return no_thermals(f, area, a, "Thermals — Esc to leave full screen".into());
    };
    let title = format!("{} — {}   [{}/{}]   ↑↓ ←→ sensor  f/Esc leave full screen", t.name, a.s.temp(t.celsius), a.sel[P_THERMAL] + 1, ts.len());
    temp_chart(f, area, a, t, block(title, a));
}

// ───────────── battery ─────────────

/// "2h 05m", "37m".
fn hm(secs: f64) -> String {
    let m = (secs / 60.0).round() as u64;
    if m >= 60 {
        format!("{}h {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

/// Samples on each side of "now" in the battery graphs (one hour at one sample per `BAT_EVERY`).
const BAT_WINDOW: usize = 360;

fn battery(f: &mut Frame, area: Rect, a: &mut App) {
    let ac = match a.ac {
        Some(true) => "AC connected",
        Some(false) => "on battery",
        None => "no AC adapter reported",
    };
    if a.batteries.is_empty() {
        let t = page_title(a, P_BATTERY, "");
        let msg = format!("No battery found in /sys/class/power_supply ({ac}). This page is for laptops.");
        return f.render_widget(Paragraph::new(msg).block(block(t, a)), area);
    }
    a.sel[P_BATTERY] = a.sel[P_BATTERY].min(a.batteries.len() - 1);
    let b = a.batteries[a.sel[P_BATTERY]].clone();
    let hist = a.bat_hist.get(&b.name);
    let watts = hist.and_then(|h| h.ema).or(b.power_w).unwrap_or(0.0);
    let eta = a.battery_eta(&b);
    let pal = Palette::of(a);

    // ── details
    let nb = if a.batteries.len() > 1 { format!("{} [{}/{}]", b.name, a.sel[P_BATTERY] + 1, a.batteries.len()) } else { b.name.clone() };
    let kind = if b.peripheral { "device" } else { "internal" };
    let mut l = vec![line("Battery", format!("{nb} ({kind})  {} {}", b.manufacturer, b.model).trim_end().to_string())];
    l.push(line("Status", format!("{} — {ac}", b.status)));
    let mut charge = vec![Span::styled(format!("{:<26}", "Charge"), Style::new().fg(Color::DarkGray))];
    match b.percent {
        Some(p) => {
            charge.extend(charts::meter(a, p, 24, Some(charts::charge_hue(a, p))));
            charge.push(Span::raw(format!(" {p:.0}%")));
        }
        None if !b.level.is_empty() => charge.push(Span::raw(b.level.clone())),
        None => charge.push(Span::styled("not reported (device asleep or disconnected)", Style::new().fg(Color::DarkGray))),
    }
    l.push(Line::from(charge));
    if let (Some(n), Some(full)) = (b.energy_now, b.energy_full) {
        l.push(line("Energy", format!("{n:.1} Wh of {full:.1} Wh")));
    }
    if let Some(w) = b.power_w {
        let dir = if b.charging() { "charging" } else if b.discharging() { "discharging" } else { "idle" };
        l.push(line("Power", format!("{w:.1} W {dir}{}", b.voltage_v.map(|v| format!("  ({v:.2} V)")).unwrap_or_default())));
    }
    l.push(line(
        if b.charging() { "Time to full" } else { "Time remaining" },
        match eta {
            Some(s) => format!("{} (estimate at {watts:.1} W)", hm(s)),
            None if b.status == "Full" => "fully charged".into(),
            None => "—".into(),
        },
    ));
    if let Some(h) = b.health() {
        l.push(line("Health", format!("{h:.0}% of design capacity ({:.1} of {:.1} Wh)", b.energy_full.unwrap_or(0.0), b.energy_design.unwrap_or(0.0))));
    }
    if let Some(c) = b.cycles {
        l.push(line("Charge cycles", c.to_string()));
    }
    if !b.technology.is_empty() {
        l.push(line("Technology", b.technology.clone()));
    }
    // a device reports no power, so its page is the charge graph only
    let has_power = b.power_w.is_some();
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(l.len() as u16 + 2), Constraint::Min(8), Constraint::Length(if has_power { 10 } else { 0 })]).split(area);
    f.render_widget(Paragraph::new(l).block(block(page_title(a, P_BATTERY, &b.status.to_lowercase()), a)), v[0]);

    // ── charge curve with forecast
    let empty = VecDeque::new();
    let (pct, pw) = hist.map_or((&empty, &empty), |h| (&h.pct, &h.watts));
    let take = |q: &VecDeque<u64>| q.iter().skip(q.len().saturating_sub(BAT_WINDOW)).map(|&x| x as f64).collect::<Vec<f64>>();
    let now = b.percent.map_or("no reading".to_string(), |p| format!("{p:.0}%"));
    let mut chart = Chart::new(Kind::Charge, block(format!("Charge — {now}  (history, then forecast at current power)"), a))
        .capacity(2 * BAT_WINDOW + 1)
        .span_secs(2.0 * BAT_WINDOW as f64 * BAT_EVERY as f64)
        .series("charge", take(pct).into_iter().map(|x| x / 10.0).collect(), None);
    // forecast: energy moves linearly at the smoothed power until empty or full
    let full = b.energy_full.unwrap_or(0.0);
    if let (Some(pct_now), true) = (b.percent, watts >= 0.5 && full > 0.0 && (b.charging() || b.discharging())) {
        let per_step = watts * BAT_EVERY as f64 / 3600.0 / full * 100.0;
        let dir = if b.charging() { 1.0 } else { -1.0 };
        let ahead: Vec<f64> = (0..=BAT_WINDOW).map(|k| (pct_now + dir * per_step * k as f64).clamp(0.0, 100.0)).collect();
        chart = chart.forecast(BAT_WINDOW, "forecast", ahead);
    } else {
        chart = chart.forecast(BAT_WINDOW, "", vec![]);
    }
    chart.render(f, v[1], a);

    // ── power curve
    if !has_power {
        return;
    }
    let hue = if b.charging() { pal.write } else { pal.read };
    let title = format!("Power {} — {:.1} W", if b.charging() { "into the battery" } else { "drawn from the battery" }, b.power_w.unwrap_or(0.0));
    Chart::new(Kind::Power, block(title, a))
        .capacity(BAT_WINDOW)
        .span_secs(BAT_WINDOW as f64 * BAT_EVERY as f64)
        .series("power", take(pw).into_iter().map(|x| x / 100.0).collect(), Some(hue))
        .render(f, v[2], a);
}

fn connections(f: &mut Frame, area: Rect, a: &mut App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(6), Constraint::Length(7)]).split(area);
    let cv = a.scope_conns();
    let rows: Vec<Vec<String>> = cv
        .iter()
        .map(|c| {
            let owner = if c.owners.is_empty() { "Kernel / unavailable".to_string() } else { let mut s = c.owners.iter().take(2).map(|o| format!("{} (PID {})", o.1, o.0)).collect::<Vec<_>>().join(", "); if c.owners.len() > 2 { s += &format!(" +{} more", c.owners.len() - 2); } s };
            vec![owner, c.proto.to_string(), c.state.clone(), c.local.clone(), if c.service.is_empty() { c.remote.clone() } else { format!("{} {}", c.remote, c.service) }, c.exposure.to_string()]
        })
        .collect();
    let det: Vec<Line> = match cv.get(a.sel[P_CONN]) {
        Some(c) => vec![
            Line::from(format!("Owners: {}", if c.owners.is_empty() { "unavailable (kernel or another user)".into() } else { c.owners.iter().map(|o| format!("{} (PID {})", o.1, o.0)).collect::<Vec<_>>().join(", ") })),
            Line::from(format!("UID: {}   Socket inode: {}", c.uid, c.inode)),
            Line::from(format!("Local: {}", c.local)),
            Line::from(format!("Remote: {}   Exposure: {}", c.remote, c.exposure)),
        ],
        None => vec![Line::from("Select a row to inspect its route and owner")],
    };
    let warn = a.conns.as_ref().map(|c| c.warnings.join(" ")).unwrap_or_default();
    drop(cv);
    let scope = ["all connections", "listening ports", "public listeners"][a.conn_scope];
    let t = page_title(a, P_CONN, &format!("{scope}{}", if a.show_ipc { " + local IPC" } else { "" }));
    let mut off = a.offset[P_CONN];
    table(f, v[0], t, &["Application", "Protocol", "State", "Local endpoint", "Remote / service", "Exposure"], &[Constraint::Min(22), Constraint::Length(13), Constraint::Length(12), Constraint::Min(22), Constraint::Min(22), Constraint::Length(15)], rows, a.sel[P_CONN], &mut off, a);
    a.offset[P_CONN] = off;
    let mut det = det;
    if !warn.is_empty() {
        det.push(Line::from(Span::styled(warn, Style::new().fg(Color::Yellow))));
    }
    f.render_widget(Paragraph::new(det).wrap(Wrap { trim: true }).block(block("Selected connection route", a)), v[1]);
}

fn open_files(f: &mut Frame, area: Rect, a: &mut App) {
    use crate::collect::fds::{self, FdKind};
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(3), Constraint::Min(6), Constraint::Length(7)]).split(area);
    // type filter bar: key, name and count of each type; the active one highlighted
    let counts = a.fd_counts();
    let on = Style::new().fg(Color::Black).bg(accent(a)).add_modifier(Modifier::BOLD);
    let mut spans = vec![Span::styled(format!(" a All {} ", counts.iter().sum::<usize>()), if a.fd_kind.is_none() { on } else { Style::new() }), Span::raw(" ")];
    for (i, k) in FdKind::ALL.iter().enumerate() {
        let st = if a.fd_kind == Some(*k) { on } else if counts[i] == 0 { Style::new().fg(Color::DarkGray) } else { Style::new() };
        spans.push(Span::styled(format!(" {} {} {} ", k.key(), k.plural(), counts[i]), st));
        spans.push(Span::raw(" "));
    }
    let scope = match a.fd_pid {
        Some(pid) => {
            let name = a.procs().iter().find(|p| p.pid == pid).map(|p| p.name.clone()).unwrap_or_else(|| "exited".into());
            format!("Type — process {name} (PID {pid}), Esc for all")
        }
        None => "Type".into(),
    };
    f.render_widget(Paragraph::new(Line::from(spans)).block(block(scope, a)), v[0]);

    let view = a.fd_view();
    let det: Vec<Line> = match view.get(a.sel[P_FILES]) {
        Some(x) => {
            let mut l = vec![Line::from(format!("{} (PID {}) fd {} — {}", x.name, x.pid, x.fd, x.kind.label())), Line::from(x.target.clone())];
            let info = fds::fdinfo(x.pid, x.fd);
            if !x.detail.is_empty() {
                l.push(Line::from(x.detail.clone()));
            }
            l.push(Line::from(info.into_iter().take(2).collect::<Vec<_>>().join("   ")));
            l
        }
        None => vec![Line::from(if a.fds.is_none() { "Reading open files…" } else { "No open file matches" })],
    };
    let total = view.len();
    let mut warn = String::new();
    if let Some(r) = &a.fds {
        if r.denied > 0 {
            warn = format!("{} of {} processes could not be read (other users'); run as root to see them all.", r.denied, r.denied + r.procs);
        }
    }
    let kind = a.fd_kind.map_or("all types".to_string(), |k| k.plural().to_lowercase());
    let t = page_title(a, P_FILES, &kind);
    let mut off = a.offset[P_FILES];
    table_lazy(
        f,
        v[1],
        t,
        &["Process", "PID", "FD", "Type", "Target", "Detail"],
        &[Constraint::Length(16), Constraint::Length(8), Constraint::Length(5), Constraint::Length(10), Constraint::Fill(3), Constraint::Fill(2)],
        total,
        |i| {
            let x = view[i];
            vec![x.name.clone(), x.pid.to_string(), x.fd.to_string(), x.kind.label().to_string(), x.target.clone(), x.detail.clone()]
        },
        a.sel[P_FILES],
        &mut off,
        a,
    );
    drop(view);
    a.offset[P_FILES] = off;
    let mut det = det;
    if !warn.is_empty() {
        det.push(Line::from(Span::styled(warn, Style::new().fg(Color::Yellow))));
    }
    f.render_widget(Paragraph::new(det).wrap(Wrap { trim: true }).block(block("Selected descriptor", a)), v[2]);
}

fn installed(f: &mut Frame, area: Rect, a: &mut App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(6), Constraint::Length(5)]).split(area);
    let av = a.app_view();
    let rows: Vec<Vec<String>> = av.iter().map(|x| vec![x.name.clone(), x.version.clone(), x.publisher.clone(), x.scope.into(), x.source.into()]).collect();
    let det: Vec<Line> = match av.get(a.sel[P_APPS]) {
        Some(x) => vec![Line::from(format!("Command: {}", x.command)), Line::from(format!("File: {}", x.file)), Line::from(format!("Installation scope: {}", x.scope))],
        None => vec![],
    };
    drop(av);
    let t = page_title(a, P_APPS, if a.show_pkgs { "with packages without desktop entries" } else { "desktop applications" });
    let mut off = a.offset[P_APPS];
    table(f, v[0], t, &["Name", "Version", "Publisher", "Scope", "Source"], &[Constraint::Min(24), Constraint::Length(18), Constraint::Min(18), Constraint::Length(17), Constraint::Length(14)], rows, a.sel[P_APPS], &mut off, a);
    a.offset[P_APPS] = off;
    f.render_widget(Paragraph::new(det).block(block("Application details", a)), v[1]);
}

fn drivers(f: &mut Frame, area: Rect, a: &mut App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(4), Constraint::Min(6)]).split(area);
    let (head, notes) = match &a.mods {
        Some(m) => {
            let loaded: Vec<_> = m.modules.iter().filter(|x| x.loaded).collect();
            let size: u64 = loaded.iter().map(|x| x.size).sum();
            (format!("Kernel modules for Linux {} — {} loaded, {} known. Module memory {} · slab {}", m.kernel_release, loaded.len(), m.modules.len(), bytes(size as f64), bytes(m.slab as f64)), m.notes.join(" "))
        }
        None => ("Reading kernel modules…".into(), String::new()),
    };
    f.render_widget(Paragraph::new(vec![Line::from(head), Line::from(Span::styled(notes, Style::new().fg(Color::Yellow)))]).block(block("Kernel memory", a)), v[0]);
    let mv = a.module_view();
    let rows: Vec<Vec<String>> = mv.iter().map(|m| vec![m.name.clone(), if m.loaded { format!("{} ({})", m.refs, m.used_by.iter().take(3).cloned().collect::<Vec<_>>().join(",")) } else { String::new() }, if m.loaded { bytes(m.size as f64) } else { String::new() }, m.state.clone(), m.source.clone()]).collect();
    drop(mv);
    let t = page_title(a, P_DRIVERS, if a.mods_loaded_only { "loaded only" } else { "all" });
    let mut off = a.offset[P_DRIVERS];
    table(f, v[1], t, &["Module", "Used by", "Size", "State", "Source"], &[Constraint::Min(22), Constraint::Min(22), Constraint::Length(10), Constraint::Length(11), Constraint::Length(12)], rows, a.sel[P_DRIVERS], &mut off, a);
    a.offset[P_DRIVERS] = off;
}

fn health(f: &mut Frame, area: Rect, a: &mut App) {
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(6), Constraint::Length(12)]).split(area);
    let Some(h) = a.health.clone() else {
        f.render_widget(Paragraph::new("Reading disk health…").block(block(page_title(a, P_HEALTH, ""), a)), area);
        return;
    };
    let rows: Vec<Vec<String>> = h
        .disks
        .iter()
        .map(|d| {
            vec![
                d.dev.clone(),
                d.model.clone(),
                d.kind.clone(),
                bytes(d.size as f64),
                crate::collect::health::verdict(d).into(),
                d.temp.map_or("n/a".into(), |t| a.s.temp(t as f64)),
                d.power_on_hours.map_or("n/a".into(), |h| format!("{h} h")),
                d.wear_used.map_or("n/a".into(), |w| format!("{w}%")),
            ]
        })
        .collect();
    let t = page_title(a, P_HEALTH, "SMART");
    let mut off = a.offset[P_HEALTH];
    table(f, v[0], t, &["Disk", "Model", "Type", "Size", "Health", "Temp", "Power on", "Wear used"], &[Constraint::Length(10), Constraint::Min(20), Constraint::Length(6), Constraint::Length(10), Constraint::Length(9), Constraint::Length(8), Constraint::Length(10), Constraint::Length(10)], rows, a.sel[P_HEALTH], &mut off, a);
    a.offset[P_HEALTH] = off;
    let mut l: Vec<Line> = Vec::new();
    for n in &h.notes {
        l.push(Line::from(Span::styled(n.clone(), Style::new().fg(Color::Yellow))));
    }
    if let Some(d) = h.disks.get(a.sel[P_HEALTH]) {
        l.push(Line::from(format!("{} {}  serial {}  firmware {}", d.dev, d.model, if d.serial.is_empty() { "n/a" } else { &d.serial }, if d.firmware.is_empty() { "n/a" } else { &d.firmware })));
        if let Some(c) = d.power_cycles {
            l.push(line("  Power cycles", c.to_string()));
        }
        for (k, val) in &d.details {
            l.push(line(&format!("  {k}"), val.clone()));
        }
        if !d.note.is_empty() {
            l.push(Line::from(Span::styled(d.note.clone(), Style::new().fg(Color::Yellow))));
        }
    }
    f.render_widget(Paragraph::new(l).wrap(Wrap { trim: true }).block(block("Selected disk", a)), v[1]);
}

// ───────────── system info ─────────────

fn sysinfo(f: &mut Frame, area: Rect, a: &mut App) {
    let mut l: Vec<Line> = Vec::new();
    if a.sysinfo.is_empty() {
        l.push(Line::from("Collecting system information…"));
    }
    for (title, rows) in &a.sysinfo {
        l.push(Line::from(Span::styled(title.clone(), Style::new().fg(accent(a)).add_modifier(Modifier::BOLD))));
        for (k, v) in rows {
            l.push(Line::from(vec![Span::styled(format!("  {k:<30}"), Style::new().fg(Color::DarkGray)), Span::raw(v.clone())]));
        }
        l.push(Line::from(""));
    }
    l.push(Line::from(Span::styled("Capabilities", Style::new().fg(accent(a)).add_modifier(Modifier::BOLD))));
    for (k, v) in capabilities(a) {
        l.push(Line::from(vec![Span::styled(format!("  {k:<30}"), Style::new().fg(Color::DarkGray)), Span::raw(v)]));
    }
    let max = l.len().saturating_sub(area.height.saturating_sub(2) as usize) as u16;
    a.sysinfo_scroll = a.sysinfo_scroll.min(max);
    f.render_widget(Paragraph::new(l).scroll((a.sysinfo_scroll, 0)).block(block(page_title(a, P_SYSINFO, ""), a)), area);
}

pub fn capabilities(a: &App) -> Vec<(String, String)> {
    let yes = |b: bool| if b { "Supported".to_string() } else { "Unsupported".to_string() };
    let root = unsafe { libc::geteuid() } == 0;
    vec![
        ("Running as root".into(), if root { "Yes".into() } else { "No — some per-process, RAPL and socket details need root".into() }),
        ("Process telemetry (/proc)".into(), yes(!a.procs().is_empty())),
        ("GPU telemetry".into(), if a.gpu_now.is_empty() { "Unsupported (no nvidia-smi / amdgpu sysfs data)".into() } else { format!("Supported ({} device(s))", a.gpu_now.len()) }),
        ("Hardware sensors (hwmon)".into(), yes(a.sensors.iter().any(|s| s.group == "Temperatures"))),
        ("Package power (RAPL)".into(), if a.restricted.is_empty() { yes(a.sensors.iter().any(|s| s.label.contains("package"))) } else { "Access needed (energy_uj is root-only)".into() }),
        ("systemd services".into(), yes(which("systemctl"))),
        ("Login sessions (loginctl)".into(), yes(which("loginctl"))),
        ("Kernel module inventory".into(), yes(std::path::Path::new("/proc/modules").exists())),
        ("Pressure stall info (PSI)".into(), yes(std::path::Path::new("/proc/pressure/memory").exists())),
        ("Sample interval".into(), format!("{} ms", a.s.refresh_ms)),
        ("Uptime of this program".into(), uptime_str(a.started.elapsed().as_secs())),
    ]
}

// ───────────── recorder ─────────────

fn recorder(f: &mut Frame, area: Rect, a: &mut App) {
    if let Some(r) = &a.replay {
        let s = &r.trace.samples[r.pos];
        let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(3), Constraint::Min(6), Constraint::Length(7)]).split(area);
        let n = r.trace.samples.len();
        let total_ms = r.trace.samples.last().map(|s| s.t_ms).unwrap_or(0);
        let title = format!("REPLAY {} — {} samples — {:.1}s of {:.1}s ({})", r.trace.host, n, s.t_ms as f64 / 1000.0, total_ms as f64 / 1000.0, if r.playing { "playing" } else { "paused" });
        let pal = Palette::of(a);
        charts::gauge(f, v[0], a, r.pos as f64 / (n.max(2) - 1) as f64, format!("{}/{n}", r.pos + 1), block(title, a), Some(pal.accent));
        // braille packs two samples per column; keep the window that fits, ending at the position
        let take = (v[1].width.saturating_sub(8) as usize * 2).max(2);
        let first = (r.pos + 1).saturating_sub(take);
        let win = &r.trace.samples[first..=r.pos];
        let span = (s.t_ms.saturating_sub(win[0].t_ms) as f64 / 1000.0) * take as f64 / win.len().max(2).saturating_sub(1).max(1) as f64;
        Chart::new(Kind::Percent, block(format!("CPU {:.0}%", s.cpu_overall), a))
            .series("CPU", win.iter().map(|s| s.cpu_overall as f64).collect(), None)
            .capacity(take)
            .span_secs(span)
            .render(f, v[1], a);
        let mut l = vec![
            line("Memory in use", bytes(s.mem_used as f64)),
            line("Network ↓ / ↑", format!("{} / {}", net_rate(s.net_rx), net_rate(s.net_tx))),
            line("Disk read / write", format!("{} / {}", rate(s.disk_read), rate(s.disk_write))),
            line("Package power", s.power_w.map(|p| format!("{p:.1} W")).unwrap_or_else(|| "n/a".into())),
        ];
        if let Some((i, t)) = s.temps.iter().enumerate().max_by(|x, y| x.1.partial_cmp(y.1).unwrap_or(std::cmp::Ordering::Equal)) {
            l.push(line("Hottest sensor", format!("{} {}", a.s.temp(*t as f64), r.trace.temp_names.get(i).cloned().unwrap_or_default())));
        }
        l.push(line("GPU utilization", s.gpu.iter().map(|g| format!("{g:.0}%")).collect::<Vec<_>>().join(" ")));
        f.render_widget(Paragraph::new(l).block(block("At the replay position   (Space play/pause, ,/. step, PgUp/PgDn ±30, x close)", a)), v[2]);
        return;
    }
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(6), Constraint::Min(5)]).split(area);
    let mut l = Vec::new();
    match &a.rec {
        Some(r) => {
            let state = if r.active { Span::styled("● RECORDING", Style::new().fg(Color::Red).add_modifier(Modifier::BOLD)) } else { Span::styled("UNSAVED", Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)) };
            l.push(Line::from(vec![state, Span::raw(format!("   {} samples   {}s", r.trace.samples.len(), r.elapsed_secs()))]));
            if r.limit_reached {
                l.push(Line::from("Safe capture limit reached; stop to save the samples collected."));
            }
            l.push(Line::from("Press r to stop, s to save, d to discard."));
        }
        None => {
            l.push(Line::from("Not recording. Press r to record detailed system telemetry (CPU per logical processor, memory, sensors, GPU, network, disk)."));
            l.push(Line::from("Saved traces are replayed with Enter."));
        }
    }
    f.render_widget(Paragraph::new(l).wrap(Wrap { trim: true }).block(block("Flight Recorder", a)), v[0]);
    let rows: Vec<Vec<String>> = a
        .traces
        .iter()
        .map(|p| vec![p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), std::fs::metadata(p).map(|m| bytes(m.len() as f64)).unwrap_or_default(), p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()])
        .collect();
    let mut off = a.offset[P_RECORDER];
    table(f, v[1], "Saved traces (*.rustytmtrace)".into(), &["File", "Size", "Folder"], &[Constraint::Min(26), Constraint::Length(10), Constraint::Min(20)], rows, a.sel[P_RECORDER], &mut off, a);
    a.offset[P_RECORDER] = off;
}

// ───────────── disk space ─────────────

fn disk_space(f: &mut Frame, area: Rect, a: &mut App) {
    let mh = (a.mounts.len() as u16 + 3).min(10);
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(mh), Constraint::Length(4), Constraint::Min(5)]).split(area);
    let rows: Vec<Vec<String>> = a
        .mounts
        .iter()
        .map(|m| {
            let used = m.total.saturating_sub(m.free);
            let p = if m.total > 0 { used as f32 / m.total as f32 * 100.0 } else { 0.0 };
            let (fill, track) = charts::meter_text(p as f64, 20);
            vec![m.mount.clone(), m.fstype.clone(), format!("{} of {} used, {} free", bytes(used as f64), bytes(m.total as f64), bytes(m.free as f64)), fill + &track]
        })
        .collect();
    let n = a.mounts.len();
    let mut off = a.offset[P_DISK];
    table(f, v[0], format!("All Disks — {n} mounted filesystems"), &["Mount", "Type", "Usage", ""], &[Constraint::Min(18), Constraint::Length(8), Constraint::Min(36), Constraint::Length(22)], rows, a.sel[P_DISK], &mut off, a);
    a.offset[P_DISK] = off;
    let s = a.scanner.snapshot();
    let status = if s.running && s.paused {
        format!("Paused {} — {} across {} files so far", s.root.display(), bytes(s.bytes as f64), s.files)
    } else if s.running {
        format!("Scanning {} — {} across {} files so far   {}", s.root.display(), bytes(s.bytes as f64), s.files, s.current)
    } else if s.stopped {
        format!("Stopped {} — {} across {} files measured", s.root.display(), bytes(s.bytes as f64), s.files)
    } else if s.done {
        format!("{} — {} across {} files", s.root.display(), bytes(s.bytes as f64), s.files)
    } else {
        "Press Enter to measure the selected disk, or c to choose a folder.".to_string()
    };
    let mut hl = vec![Line::from(status)];
    if s.unreadable > 0 {
        hl.push(Line::from(Span::styled(format!("{} item(s) could not be measured", s.unreadable), Style::new().fg(Color::Yellow))));
    }
    f.render_widget(Paragraph::new(hl).block(block("Scan", a)), v[1]);
    let accent_rgb = Palette::of(a).accent;
    let cats: Vec<Line> = CATEGORIES.iter().enumerate().map(|(i, c)| {
        let p = if s.bytes > 0 { s.by_cat[i] as f64 / s.bytes as f64 * 100.0 } else { 0.0 };
        let mut l = vec![Span::raw(format!("{c:<13} "))];
        l.extend(charts::meter(a, p, 24, Some(accent_rgb)));
        l.push(Span::raw(format!(" {p:>5.1}%  {}", bytes(s.by_cat[i] as f64))));
        Line::from(l)
    }).collect();
    let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(56), Constraint::Min(20)]).split(v[2]);
    f.render_widget(Paragraph::new(cats).block(block("By category", a)), cols[0]);
    let (title, rows): (&str, Vec<Vec<String>>) = match a.disk_view {
        0 => {
            let mut e: Vec<_> = s.by_ext.iter().collect();
            e.sort_by(|x, y| y.1 .1.cmp(&x.1 .1));
            ("Largest Types (v: switch)", e.into_iter().take(50).map(|(k, (n, sz))| vec![if k.is_empty() { "(no extension)".into() } else { format!(".{k}") }, format!("{n} files"), bytes(*sz as f64)]).collect())
        }
        1 => ("Largest Folders (v: switch)", s.top_dirs.iter().take(50).map(|(sz, p)| vec![p.to_string_lossy().into_owned(), String::new(), bytes(*sz as f64)]).collect()),
        _ => ("Largest Files (v: switch)", s.top_files.iter().take(50).map(|(sz, p)| vec![p.to_string_lossy().into_owned(), String::new(), bytes(*sz as f64)]).collect()),
    };
    let mut off2 = 0;
    table(f, cols[1], title.into(), &["Name", "", "Size"], &[Constraint::Min(20), Constraint::Length(12), Constraint::Length(10)], rows, usize::MAX / 2, &mut off2, a);
}

// ───────────── benchmarks ─────────────

fn fmt_res(v: Option<f64>, unit: &str) -> String {
    v.map(|x| format!("{x:.1} {unit}")).unwrap_or_else(|| "—".into())
}

fn benchmarks(f: &mut Frame, area: Rect, a: &mut App) {
    let s = a.bench.snapshot();
    let v = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(3), Constraint::Length(13), Constraint::Min(4)]).split(area);
    let p = s.progress.clamp(0.0, 1.0) as f64;
    charts::gauge(f, v[0], a, p, format!("{:.0}%", p * 100.0), block(format!("Benchmark progress — {}", if s.label.is_empty() { "Ready" } else { &s.label }), a), Some(Palette::of(a).accent));
    let r: &BenchResult = if s.finished || s.cancelled { &s.result } else { a.bench_hist.last().unwrap_or(&s.result) };
    let mut l = vec![
        Line::from(Span::styled(format!("Score {}", r.score.map(|x| format!("{x:.0}")).unwrap_or_else(|| "—".into())), Style::new().add_modifier(Modifier::BOLD).fg(accent(a)))),
        line("CPU single core", fmt_res(r.cpu_single_mops, "Mops/sec")),
        line("CPU all cores", fmt_res(r.cpu_multi_gops, "Gop/sec")),
        line("Disk read", fmt_res(r.disk_read_mbs, "MB/sec")),
        line("Disk write", fmt_res(r.disk_write_mbs, "MB/sec")),
        line("Internet download", fmt_res(r.net_down_mbps, "Mb/s")),
        line("Internet upload", fmt_res(r.net_up_mbps, "Mb/s")),
        line("GPU compute (FP32)", if r.gpu_device.is_empty() { fmt_res(r.gpu_gflops, "GFLOPS") } else { format!("{} — {}", fmt_res(r.gpu_gflops, "GFLOPS"), r.gpu_device) }),
        line("GPU memory copy", fmt_res(r.gpu_mem_gbs, "GB/sec")),
        line("Test folder", a.bench_dir.to_string_lossy().into_owned()),
    ];
    for e in &s.errors {
        l.push(Line::from(Span::styled(e.clone(), Style::new().fg(Color::Red))));
    }
    l.push(Line::from(Span::styled("Score is baselined to 100 for this program's own reference figures; compare only between runs of RustyTM.", Style::new().fg(Color::DarkGray))));
    f.render_widget(Paragraph::new(l).block(block("Results", a)), v[1]);
    let rows: Vec<Vec<String>> = a
        .bench_hist
        .iter()
        .rev()
        .map(|h| vec![fmt_time(h.at), h.score.map(|x| format!("{x:.0}")).unwrap_or_default(), fmt_res(h.cpu_single_mops, "M"), fmt_res(h.cpu_multi_gops, "G"), fmt_res(h.disk_read_mbs, "MB"), fmt_res(h.disk_write_mbs, "MB"), fmt_res(h.gpu_gflops, "GF"), fmt_res(h.net_down_mbps, "Mb")])
        .collect();
    let mut off = 0;
    table(f, v[2], "Benchmark history".into(), &["When", "Score", "1 core", "All cores", "Disk read", "Disk write", "GPU", "Download"], &[Constraint::Length(17), Constraint::Length(6), Constraint::Length(14), Constraint::Length(12), Constraint::Length(14), Constraint::Length(14), Constraint::Length(12), Constraint::Length(14)], rows, usize::MAX / 2, &mut off, a);
}

pub fn fmt_time(secs: u64) -> String {
    unsafe {
        let t = secs as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
    }
}

// ───────────── settings ─────────────

fn settings(f: &mut Frame, area: Rect, a: &mut App) {
    let s = &a.s;
    let vals: Vec<String> = vec![
        if s.fahrenheit { "Fahrenheit".into() } else { "Celsius".into() },
        onoff(s.show_exited),
        onoff(s.smooth_cpu),
        onoff(s.process_tree),
        onoff(s.per_core_cpu),
        onoff(s.combined_gpus),
        onoff(s.combined_disks),
        onoff(s.combined_network),
        if s.net_bits { "Bits per second".into() } else { "Bytes per second".into() },
        onoff(s.status_bar),
        onoff(s.sidebar),
        format!("{} ms", s.refresh_ms),
        onoff(s.light_theme),
        onoff(s.confirm_stop_scan),
        match (s.mcp_enabled, a.mcp.is_some(), &a.mcp_error) {
            (false, _, _) => "Off".into(),
            (true, true, _) => "On".into(),
            (true, false, Some(_)) => "Error".into(),
            (true, false, None) => "Starting".into(),
        },
        if s.mcp_allow_actions { "On".into() } else { "Off (read-only)".into() },
        s.mcp_port.to_string(),
        String::new(),
        String::new(),
        String::new(),
    ];
    let rows: Vec<Vec<String>> = SETTINGS_ITEMS.iter().zip(vals).map(|(n, v)| vec![n.to_string(), v]).collect();
    let parts = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(5), Constraint::Length(5)]).split(area);
    let mut off = a.offset[P_SETTINGS];
    let hint = format!("settings file: {}", crate::settings::path().display());
    table(f, parts[0], format!("Settings — {hint}"), &["Setting", "Value"], &[Constraint::Min(40), Constraint::Length(16)], rows, a.sel[P_SETTINGS], &mut off, a);
    a.offset[P_SETTINGS] = off;
    let lines: Vec<Line> = match (&a.mcp, &a.mcp_error) {
        (Some(h), _) => vec![
            Line::from(format!("Listening on {} ({}). Clients need the access token.", h.url().unwrap_or_else(|| "stdio".into()), if s.mcp_allow_actions { "actions allowed" } else { "read-only" })),
            Line::from(Span::styled(h.claude_command().unwrap_or_default(), Style::default().fg(Color::DarkGray))),
        ],
        (None, Some(e)) if s.mcp_enabled => vec![Line::from(Span::styled(format!("Not running: {e}"), Style::default().fg(Color::Red))), Line::from("Choose another port, or turn the server off and on again.")],
        _ => vec![Line::from("Off. Turn it on to let an AI assistant (MCP client) read RustyTM's data; actions are a separate setting.")],
    };
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }).block(block("MCP server", a)), parts[1]);
}

fn onoff(b: bool) -> String {
    if b { "On".into() } else { "Off".into() }
}

// ───────────── overlays ─────────────

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

fn overlays(f: &mut Frame, area: Rect, a: &App) {
    if let Some(o) = &a.overlay {
        let r = centered(area, area.width.saturating_sub(6), area.height.saturating_sub(4));
        f.render_widget(Clear, r);
        f.render_widget(Paragraph::new(o.text.clone()).scroll((o.scroll, 0)).block(block(format!("{} — Esc to close", o.title), a)), r);
    }
    if let Some(p) = &a.prompt {
        let r = Rect { x: area.x, y: area.y + area.height.saturating_sub(3), width: area.width, height: 3.min(area.height) };
        f.render_widget(Clear, r);
        f.render_widget(Paragraph::new(format!("{}▏", p.buf)).block(block(format!("{} — Enter to accept, Esc to cancel", p.label), a)), r);
    }
    if let Some(c) = &a.confirm {
        let text = match c {
            Confirm::Signal { text, .. } => text.clone(),
            Confirm::StopScan => "Stop scanning? Stopping keeps what has been measured so far on screen.".into(),
            Confirm::ClearHistory => "This removes every recorded run. There is no undo.".into(),
            Confirm::Disconnect(id, u) => format!("Sign off session {id} of {u}? This ends the session and closes everything running in it."),
            Confirm::Quit => "The captured Flight Recorder trace is unsaved. Quit and discard it?".into(),
            Confirm::DiscardTrace => "Close and discard the captured trace?".into(),
            Confirm::Uninstall { text, .. } => text.clone(),
            Confirm::ResetSettings => "Reset every setting to its default?".into(),
        };
        let r = centered(area, 64, 7);
        f.render_widget(Clear, r);
        f.render_widget(Paragraph::new(vec![Line::from(text), Line::from(""), Line::from("y / Enter = yes     any other key = no")]).wrap(Wrap { trim: true }).block(block("Confirm", a)), r);
    }
    if a.help {
        let text = "Pages:   Tab / Shift-Tab / [ ] / ← →\nQuit:    q or Ctrl-C        Filter: /  (Esc clears)\nSidebar: b                   Status bar: B\nRun new task: N              Help: ?\n\nProcesses:  ↑↓ PgUp PgDn  Enter details  x terminate (SIGTERM)  K kill (SIGKILL)\n            X terminate/force the whole tree (x then X)  p suspend  c continue\n            s send signal  n nice  a affinity  t tree  Space fold  E fold all\n            e show exited  v values/percent  < > sort column  o order  C copy cmdline\n            Y copy name  W search online  m write a sample report  F open files\n\nOpen files:  a all types  f files  d directories  v devices  p pipes  s sockets\n             i anon inodes (eventfd, epoll…)  o other  t/T cycle types\n             P only the selected row's process (Esc or P: all)  Enter details\n             g go to process  C copy target  r reload\n\nPerformance:  ↑↓ device  g CPU graph mode (CPU only)  K kernel times (CPU only)\n               c combine disks, networks and GPUs (All disks / All networks / All GPUs)\n\nThermals:  ↑↓ / n p cycle sensors  v dashboard / single sensor  f or Enter full screen\n          (full screen: ←→ also cycle, Esc or f to leave)\n\nFlight Recorder:  r record  s save  d discard  Enter replay  Space play/pause  ,/. step\n                  PgUp/PgDn ±30 samples  x close replay\n\nDisk space:  Enter measure selected disk  c choose folder to measure\n\nBenchmarks:  a all  c cpu  d disk  g gpu  i internet  f folder  C clear history";
        let w = text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as u16 + 2;
        let r = centered(area, w, text.lines().count() as u16 + 2);
        f.render_widget(Clear, r);
        f.render_widget(Paragraph::new(text).block(block("Help — press any key", a)), r);
    }
}
