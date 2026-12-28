//! Line icons, drawn on a grid of 24 by 24. They need no picture files and stay sharp in any size.
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Icon {
    Alert, Attach, Bell, BellOff, Chat, Close, Collapse, Compose, Copy, Devices, Down, Download, Edit, Emoji, Expand, Explore, Export, Eye, File, Flag, Forward, Grid, Hand, HangUp, Home, Info,
    Key, Leave, Link, Location, Lock, LockOff, Mic, MicOff, More, Pause, People, Person, Pin, Play, Plus, Poll, React, Reply, Right, Screen, Search, Send, Settings, Shield, Sort, Spotlight, Star, Threads, Trash, Video, VideoOff, Voice, Widget,
}

type Points<'a> = &'a [(f32, f32)];

struct Pen<'a> { painter: &'a Painter, corner: Pos2, unit: f32, stroke: Stroke }

impl Pen<'_> {
    fn at(&self, (x, y): (f32, f32)) -> Pos2 { self.corner + vec2(x, y) * self.unit }

    /// A line with round ends.
    fn line(&self, points: Points) {
        let points: Vec<Pos2> = points.iter().map(|p| self.at(*p)).collect();
        for end in [points.first(), points.last()].into_iter().flatten() { self.painter.circle_filled(*end, self.stroke.width / 2.0, self.stroke.color); }
        self.painter.line(points, self.stroke);
    }

    fn closed(&self, points: Points) { self.painter.add(Shape::closed_line(points.iter().map(|p| self.at(*p)).collect(), self.stroke)); }
    fn fill(&self, points: Points) { self.painter.add(Shape::convex_polygon(points.iter().map(|p| self.at(*p)).collect(), self.stroke.color, Stroke::NONE)); }
    fn ring(&self, x: f32, y: f32, r: f32) { self.painter.circle_stroke(self.at((x, y)), r * self.unit, self.stroke); }
    fn dot(&self, x: f32, y: f32, r: f32) { self.painter.circle_filled(self.at((x, y)), r * self.unit, self.stroke.color); }

    /// Part of a circle, in degrees that run clockwise from the right.
    fn arc(&self, x: f32, y: f32, r: f32, from: f32, to: f32) {
        let steps = ((to - from).abs() / 12.0).ceil().max(2.0) as usize;
        let points: Vec<_> = (0..=steps).map(|i| { let (sin, cos) = (from + (to - from) * i as f32 / steps as f32).to_radians().sin_cos(); (x + cos * r, y + sin * r) }).collect();
        self.line(&points);
    }

    fn frame(&self, left: f32, top: f32, right: f32, bottom: f32, r: f32) {
        self.painter.rect_stroke(Rect::from_min_max(self.at((left, top)), self.at((right, bottom))), CornerRadius::from(r * self.unit), self.stroke, StrokeKind::Middle);
    }
}

pub(super) fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    let unit = side / 24.0;
    let pen = Pen { painter, corner: rect.center() - vec2(side, side) / 2.0, unit, stroke: Stroke::new((1.8 * unit).max(1.2), color) };
    let phone: Points = &[(3.8, 6.2), (6.3, 3.6), (8.2, 4.2), (10.0, 8.1), (9.4, 9.5), (8.0, 10.8), (10.2, 13.8), (13.2, 16.0), (14.5, 14.6), (15.9, 14.0), (19.8, 15.8), (20.4, 17.7), (17.8, 20.2), (12.5, 19.4), (7.2, 16.8), (4.6, 11.5)];
    let slash = || pen.line(&[(4.0, 4.0), (20.0, 20.0)]);
    let bubble = || pen.closed(&[(5.0, 4.5), (19.0, 4.5), (20.5, 6.0), (20.5, 15.0), (19.0, 16.5), (8.5, 16.5), (3.5, 20.5), (3.5, 6.0)]);
    match icon {
        Icon::Alert => { pen.ring(12.0, 12.0, 9.5); pen.line(&[(12.0, 7.0), (12.0, 12.8)]); pen.dot(12.0, 16.6, 1.5); }
        Icon::Attach => {
            pen.line(&[(19.5, 11.0), (11.5, 19.0)]);
            pen.arc(8.0, 15.5, 4.95, 45.0, 225.0);
            pen.line(&[(4.5, 12.0), (12.5, 4.0)]);
            pen.arc(14.6, 6.1, 2.97, 225.0, 405.0);
            pen.line(&[(16.7, 8.2), (9.6, 15.3)]);
            pen.arc(8.9, 14.6, 1.0, 45.0, 225.0);
            pen.line(&[(8.2, 13.9), (14.0, 8.1)]);
        }
        Icon::Bell | Icon::BellOff => {
            pen.closed(&[(4.5, 17.5), (6.2, 15.0), (6.2, 10.5), (7.6, 6.8), (12.0, 4.5), (16.4, 6.8), (17.8, 10.5), (17.8, 15.0), (19.5, 17.5)]);
            pen.arc(12.0, 18.5, 2.4, 20.0, 160.0);
            if icon == Icon::BellOff { slash(); }
        }
        Icon::Chat => bubble(),
        Icon::Close => { pen.line(&[(6.0, 6.0), (18.0, 18.0)]); pen.line(&[(18.0, 6.0), (6.0, 18.0)]); }
        Icon::Collapse => { for (a, b, c) in [((4.0, 10.0), (10.0, 10.0), (10.0, 4.0)), ((14.0, 20.0), (14.0, 14.0), (20.0, 14.0))] { pen.line(&[a, b, c]); } pen.line(&[(10.0, 10.0), (4.0, 4.0)]); pen.line(&[(14.0, 14.0), (20.0, 20.0)]); }
        Icon::Compose => { pen.line(&[(11.5, 5.0), (5.0, 5.0), (5.0, 19.0), (19.0, 19.0), (19.0, 12.5)]); pen.closed(&[(18.2, 3.2), (20.8, 5.8), (12.6, 14.0), (9.4, 14.6), (10.0, 11.4)]); }
        Icon::Copy => { pen.frame(9.0, 9.0, 20.0, 20.0, 2.0); pen.line(&[(5.5, 15.0), (4.0, 15.0), (4.0, 4.0), (15.0, 4.0), (15.0, 5.5)]); }
        Icon::Devices => { pen.line(&[(11.0, 18.0), (3.0, 18.0)]); pen.line(&[(5.0, 15.0), (5.0, 5.5), (19.5, 5.5)]); pen.frame(14.0, 9.0, 20.5, 19.0, 1.5); }
        Icon::Down => pen.line(&[(7.0, 9.5), (12.0, 14.5), (17.0, 9.5)]),
        Icon::Download | Icon::Export => {
            pen.line(&[(12.0, 4.0), (12.0, 15.0)]);
            if icon == Icon::Export { pen.line(&[(7.5, 8.5), (12.0, 4.0), (16.5, 8.5)]); } else { pen.line(&[(7.5, 10.5), (12.0, 15.0), (16.5, 10.5)]); }
            pen.line(&[(4.5, 16.0), (4.5, 20.0), (19.5, 20.0), (19.5, 16.0)]);
        }
        Icon::Edit => pen.closed(&[(16.0, 4.0), (20.0, 8.0), (8.5, 19.5), (4.0, 20.0), (4.5, 15.5)]),
        Icon::Emoji => { pen.ring(12.0, 12.0, 9.0); pen.dot(8.8, 10.0, 1.25); pen.dot(15.2, 10.0, 1.25); pen.arc(12.0, 12.2, 4.6, 25.0, 155.0); }
        Icon::Expand => { for (a, b, c) in [((4.0, 10.0), (4.0, 4.0), (10.0, 4.0)), ((14.0, 20.0), (20.0, 20.0), (20.0, 14.0))] { pen.line(&[a, b, c]); } pen.line(&[(4.0, 4.0), (10.0, 10.0)]); pen.line(&[(14.0, 14.0), (20.0, 20.0)]); }
        Icon::Explore => { pen.ring(12.0, 12.0, 9.0); pen.closed(&[(16.0, 8.0), (13.6, 13.6), (8.0, 16.0), (10.4, 10.4)]); }
        Icon::Eye => { pen.arc(12.0, 17.5, 10.0, 215.0, 325.0); pen.arc(12.0, 6.5, 10.0, 35.0, 145.0); pen.ring(12.0, 12.0, 2.8); }
        Icon::File => { pen.closed(&[(6.0, 3.0), (14.0, 3.0), (18.5, 7.5), (18.5, 21.0), (6.0, 21.0)]); pen.line(&[(14.0, 3.0), (14.0, 7.5), (18.5, 7.5)]); }
        Icon::Flag => { pen.line(&[(5.5, 21.0), (5.5, 4.0), (18.5, 4.0), (15.5, 8.5), (18.5, 13.0), (5.5, 13.0)]); }
        Icon::Forward => { pen.line(&[(15.0, 6.0), (20.0, 11.0), (15.0, 16.0)]); pen.line(&[(20.0, 11.0), (9.0, 11.0), (5.6, 13.0), (4.0, 18.0)]); }
        Icon::Grid => for (x, y) in [(4.0, 4.0), (13.5, 4.0), (4.0, 13.5), (13.5, 13.5)] { pen.frame(x, y, x + 6.5, y + 6.5, 1.5); },
        Icon::Hand => {
            for (x, top, low) in [(9.0, 5.5, 13.0), (12.0, 4.0, 12.0), (15.0, 5.5, 12.0), (18.0, 8.5, 14.0)] { pen.line(&[(x, low), (x, top)]); }
            pen.line(&[(9.0, 13.0), (9.0, 14.5), (6.0, 11.8), (4.6, 13.2), (8.6, 19.2), (11.5, 21.0), (15.0, 20.6), (17.4, 18.0), (18.0, 14.0)]);
        }
        Icon::HangUp => pen.closed(&[(3.0, 13.5), (4.0, 10.8), (8.0, 8.8), (12.0, 8.2), (16.0, 8.8), (20.0, 10.8), (21.0, 13.5), (19.6, 15.6), (16.0, 14.6), (15.3, 12.2), (12.0, 11.6), (8.7, 12.2), (8.0, 14.6), (4.4, 15.6)]),
        Icon::Home => pen.closed(&[(4.0, 10.5), (12.0, 4.0), (20.0, 10.5), (20.0, 20.0), (14.5, 20.0), (14.5, 14.5), (9.5, 14.5), (9.5, 20.0), (4.0, 20.0)]),
        Icon::Info => { pen.ring(12.0, 12.0, 9.0); pen.dot(12.0, 7.9, 1.25); pen.line(&[(12.0, 11.5), (12.0, 16.4)]); }
        Icon::Key => { pen.ring(8.0, 16.0, 4.2); pen.line(&[(11.0, 13.0), (20.0, 4.0)]); pen.line(&[(16.0, 8.0), (19.0, 11.0)]); }
        Icon::Leave => { pen.line(&[(13.0, 4.0), (5.0, 4.0), (5.0, 20.0), (13.0, 20.0)]); pen.line(&[(10.0, 12.0), (20.0, 12.0)]); pen.line(&[(16.0, 8.0), (20.0, 12.0), (16.0, 16.0)]); }
        Icon::Link => {
            pen.line(&[(9.3, 14.7), (14.7, 9.3)]);
            pen.line(&[(10.8, 7.6), (13.4, 5.0), (15.9, 4.0), (18.5, 5.5), (20.0, 8.1), (19.0, 10.6), (16.4, 13.2)]);
            pen.line(&[(13.2, 16.4), (10.6, 19.0), (8.1, 20.0), (5.5, 18.5), (4.0, 15.9), (5.0, 13.4), (7.6, 10.8)]);
        }
        Icon::Location => { pen.arc(12.0, 10.0, 6.5, 150.0, 390.0); pen.line(&[(6.37, 13.25), (12.0, 21.0), (17.63, 13.25)]); pen.ring(12.0, 10.0, 2.2); }
        Icon::Lock | Icon::LockOff => {
            pen.frame(5.0, 11.0, 19.0, 20.5, 2.0);
            pen.line(&[(8.0, 11.0), (8.0, 8.0)]);
            if icon == Icon::Lock { pen.arc(12.0, 8.0, 4.0, 180.0, 360.0); pen.line(&[(16.0, 8.0), (16.0, 11.0)]); } else { pen.arc(12.0, 8.0, 4.0, 180.0, 325.0); }
        }
        Icon::Mic | Icon::MicOff => {
            pen.frame(9.0, 3.0, 15.0, 14.0, 3.0);
            pen.arc(12.0, 11.0, 6.5, 0.0, 180.0);
            pen.line(&[(12.0, 17.5), (12.0, 21.0)]);
            if icon == Icon::MicOff { slash(); }
        }
        Icon::More => for x in [6.0, 12.0, 18.0] { pen.dot(x, 12.0, 1.7); },
        Icon::Pause => for x in [6.5, 13.5] { pen.fill(&[(x, 5.0), (x + 4.0, 5.0), (x + 4.0, 19.0), (x, 19.0)]); },
        Icon::People => {
            pen.ring(9.0, 8.5, 3.6);
            pen.arc(9.0, 20.5, 6.5, 180.0, 360.0);
            pen.arc(15.0, 8.5, 3.6, -75.0, 75.0);
            pen.arc(14.5, 20.5, 6.5, -65.0, 0.0);
        }
        Icon::Person => { pen.ring(12.0, 8.0, 4.0); pen.arc(12.0, 21.0, 7.5, 180.0, 360.0); }
        Icon::Pin => { pen.line(&[(8.0, 4.0), (16.0, 4.0)]); pen.line(&[(9.8, 4.0), (9.8, 10.0), (6.5, 14.5), (17.5, 14.5), (14.2, 10.0), (14.2, 4.0)]); pen.line(&[(12.0, 14.5), (12.0, 20.5)]); }
        Icon::Play => pen.fill(&[(8.0, 5.0), (19.0, 12.0), (8.0, 19.0)]),
        Icon::Plus => { pen.line(&[(12.0, 5.0), (12.0, 19.0)]); pen.line(&[(5.0, 12.0), (19.0, 12.0)]); }
        Icon::Poll => { pen.frame(3.5, 3.5, 20.5, 20.5, 2.5); for (x, top) in [(8.0, 11.0), (12.0, 7.5), (16.0, 13.5)] { pen.line(&[(x, 16.5), (x, top)]); } }
        Icon::React => {
            pen.arc(11.0, 13.0, 8.0, 0.0, 270.0);
            pen.dot(8.3, 11.3, 1.15);
            pen.dot(13.7, 11.3, 1.15);
            pen.arc(11.0, 13.0, 4.0, 25.0, 155.0);
            pen.line(&[(18.5, 2.5), (18.5, 8.5)]);
            pen.line(&[(15.5, 5.5), (21.5, 5.5)]);
        }
        Icon::Reply => { pen.line(&[(9.0, 6.0), (4.0, 11.0), (9.0, 16.0)]); pen.line(&[(4.0, 11.0), (15.0, 11.0), (18.4, 13.0), (20.0, 18.0)]); }
        Icon::Right => pen.line(&[(9.5, 7.0), (14.5, 12.0), (9.5, 17.0)]),
        Icon::Screen => { pen.frame(3.0, 4.5, 21.0, 17.0, 2.0); pen.line(&[(12.0, 14.0), (12.0, 8.0)]); pen.line(&[(9.3, 10.5), (12.0, 7.8), (14.7, 10.5)]); pen.line(&[(8.0, 20.5), (16.0, 20.5)]); }
        Icon::Search => { pen.ring(10.8, 10.8, 6.6); pen.line(&[(15.7, 15.7), (20.0, 20.0)]); }
        Icon::Send => { pen.closed(&[(4.5, 4.5), (20.5, 12.0), (4.5, 19.5), (7.0, 12.0)]); pen.line(&[(7.0, 12.0), (13.0, 12.0)]); }
        Icon::Settings => {
            let teeth: Vec<(f32, f32)> = (0..8).flat_map(|i| [(-14.0, 6.9), (-9.0, 9.3), (9.0, 9.3), (14.0, 6.9)].map(|(turn, r): (f32, f32)| { let (sin, cos) = (i as f32 * 45.0 + turn).to_radians().sin_cos(); (12.0 + cos * r, 12.0 + sin * r) })).collect();
            pen.closed(&teeth);
            pen.ring(12.0, 12.0, 3.0);
        }
        Icon::Shield => pen.closed(&[(12.0, 3.0), (19.0, 5.8), (19.0, 12.0), (16.6, 17.0), (12.0, 21.0), (7.4, 17.0), (5.0, 12.0), (5.0, 5.8)]),
        Icon::Sort => { pen.line(&[(4.0, 7.0), (20.0, 7.0)]); pen.line(&[(7.0, 12.0), (17.0, 12.0)]); pen.line(&[(10.0, 17.0), (14.0, 17.0)]); }
        Icon::Spotlight => { pen.frame(3.0, 5.0, 15.0, 19.0, 1.5); for y in [5.0, 14.0] { pen.frame(18.0, y, 21.0, y + 5.0, 1.0); } }
        Icon::Star => {
            let points: Vec<(f32, f32)> = (0..10).map(|i| { let (sin, cos) = (i as f32 * 36.0 - 90.0).to_radians().sin_cos(); let r = if i % 2 == 0 { 9.2 } else { 4.0 }; (12.0 + cos * r, 12.6 + sin * r) }).collect();
            pen.closed(&points);
        }
        Icon::Threads => { bubble(); pen.line(&[(8.0, 8.8), (16.0, 8.8)]); pen.line(&[(8.0, 12.4), (13.0, 12.4)]); }
        Icon::Trash => { pen.line(&[(4.0, 6.5), (20.0, 6.5)]); pen.line(&[(9.0, 6.5), (9.0, 3.8), (15.0, 3.8), (15.0, 6.5)]); pen.line(&[(6.0, 6.5), (7.0, 20.5), (17.0, 20.5), (18.0, 6.5)]); }
        Icon::Video | Icon::VideoOff => { pen.frame(2.8, 6.2, 15.2, 17.8, 2.2); pen.closed(&[(15.2, 11.0), (21.2, 7.6), (21.2, 16.4), (15.2, 13.0)]); if icon == Icon::VideoOff { slash(); } }
        Icon::Voice => pen.closed(phone),
        Icon::Widget => { for (x, y) in [(4.0, 4.0), (4.0, 13.5), (13.5, 13.5)] { pen.frame(x, y, x + 6.5, y + 6.5, 1.5); } pen.closed(&[(16.75, 2.8), (21.2, 7.25), (16.75, 11.7), (12.3, 7.25)]); }
    }
}

/// A filled shield with a check mark, for people whose keys are known to be theirs.
pub(super) fn badge(painter: &Painter, rect: Rect, fill: Color32, mark: Color32) {
    let unit = rect.width().min(rect.height()) / 24.0;
    let pen = Pen { painter, corner: rect.center() - vec2(12.0, 12.0) * unit, unit, stroke: Stroke::new(2.8 * unit, fill) };
    pen.fill(&[(12.0, 1.5), (21.0, 5.0), (21.0, 12.0), (18.0, 18.0), (12.0, 22.5), (6.0, 18.0), (3.0, 12.0), (3.0, 5.0)]);
    Pen { stroke: Stroke::new((2.8 * unit).max(1.3), mark), ..pen }.line(&[(7.5, 12.0), (10.8, 15.3), (16.5, 8.8)]);
}

/// Where a small icon goes that stands in the middle of `rect`.
pub(super) fn within(rect: Rect, side: f32) -> Rect { Rect::from_center_size(rect.center(), vec2(side, side)) }

/// Where the icon in front of a row's text goes.
pub(super) fn before(rect: Rect) -> Rect { Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(20.0, 20.0)) }
