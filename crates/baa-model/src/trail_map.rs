//! A trail as a map: a lane for each tab, a stop for each page, in the order you went. The big
//! map, the Fold's thumbnails, the live trail and the ASCII look all draw this one shape.

use std::collections::HashMap;

use crate::{How, TabId, Trail, Visit};

/// Stayed this long, a page counts as read; less is passing through.
const READ_SECS: i64 = 45;
/// Nothing for this long is worth a line of its own.
const AWAY_SECS: i64 = 10 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Read,
    Passed,
    /// Back on a page that was still open.
    Ring,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    /// Index into the trail's visits.
    pub visit: usize,
    pub lane: usize,
    /// You went there and came back: it stands a step to the side of its lane.
    pub aside: bool,
    pub mark: Mark,
    /// The line to it is a link you followed, from the stop before.
    pub followed: bool,
    /// How long nothing happened before it, if that is worth saying.
    pub away: Option<i64>,
    pub secs: i64,
    /// Files downloaded from it.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lane {
    pub tab: TabId,
    pub first: usize,
    /// Closed after this stop.
    pub closed: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Map {
    pub lanes: Vec<Lane>,
    pub stops: Vec<Stop>,
    /// The stop you are on, or stopped at.
    pub here: usize,
    /// When you left it (unix seconds).
    pub until: i64,
}

impl Trail {
    pub fn map(&self) -> Map {
        let mut lanes: Vec<Lane> = Vec::new();
        let mut stops: Vec<Stop> = Vec::new();
        // The stop each visit is at: a visit back is at the page it went back to.
        let mut at: HashMap<i64, usize> = HashMap::new();
        let mut last: Option<&Visit> = None;
        let mut here = 0;
        for (i, v) in self.visits.iter().enumerate() {
            let from = v.from.and_then(|f| at.get(&f).copied());
            match v.how {
                How::Closed => {
                    if let Some(lane) = lanes.iter_mut().find(|l| l.tab == v.tab) {
                        lane.closed = Some(stops.len().saturating_sub(1));
                    }
                    continue;
                }
                How::Download => {
                    if let Some(stop) = from {
                        stops[stop].files.push(v.title.clone());
                    }
                    continue;
                }
                How::Back => {
                    if let Some(target) = from {
                        let lane = stops[target].lane;
                        for s in stops[target + 1..].iter_mut().filter(|s| s.lane == lane) {
                            s.aside = true;
                        }
                        stops[target].secs += v.secs;
                        at.insert(v.id, target);
                        here = target;
                        last = Some(v);
                        continue;
                    }
                }
                How::Link | How::Jump | How::Return => {}
            }
            let lane = lanes.iter().position(|l| l.tab == v.tab).unwrap_or_else(|| {
                lanes.push(Lane { tab: v.tab, first: stops.len(), closed: None });
                lanes.len() - 1
            });
            lanes[lane].closed = None;
            here = stops.len();
            at.insert(v.id, here);
            stops.push(Stop {
                visit: i,
                lane,
                aside: false,
                mark: if v.how == How::Return { Mark::Ring } else { Mark::Passed },
                followed: v.how == How::Link && last.is_some_and(|l| v.from == Some(l.id)),
                away: last.map(|l| v.at - l.at - l.secs).filter(|gap| *gap >= AWAY_SECS),
                secs: v.secs,
                files: Vec::new(),
            });
            last = Some(v);
        }
        for s in stops.iter_mut().filter(|s| s.secs >= READ_SECS && s.mark == Mark::Passed) {
            s.mark = Mark::Read;
        }
        Map { lanes, stops, here, until: last.map_or(0, |v| v.at + v.secs) }
    }

    /// The user's name for it, else the title of the page read longest.
    // ponytail: no model names it. baa-ondevice names tab groups; ask it here if titles read badly.
    pub fn title(&self) -> &str {
        if !self.name.is_empty() {
            return &self.name;
        }
        let pages = || self.visits.iter().filter(|v| !v.title.is_empty() && matches!(v.how, How::Link | How::Jump));
        // The first of equals, so a trail does not take a new name with each page passed.
        let longest = pages().rev().max_by_key(|v| v.secs);
        longest.map_or_else(|| self.visits.first().map_or("", |v| &v.url), |v| &v.title)
    }

    /// The stops you came through to `stop`, from the first to it.
    pub fn way_to(&self, map: &Map, stop: usize) -> Vec<usize> {
        let by_id: HashMap<i64, &Visit> = self.visits.iter().map(|v| (v.id, v)).collect();
        let stop_of: HashMap<i64, usize> = map.stops.iter().enumerate().map(|(i, s)| (self.visits[s.visit].id, i)).collect();
        let mut way = Vec::new();
        let mut v = map.stops.get(stop).map(|s| &self.visits[s.visit]);
        // Always backwards in time, so it ends even if the rows were tampered with.
        while let Some(visit) = v {
            way.extend(stop_of.get(&visit.id));
            v = visit.from.filter(|f| *f < visit.id).and_then(|f| by_id.get(&f).copied());
        }
        way.reverse();
        way
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Step, Store, SpaceId};

    /// The design's trail, "Three days in Lofoten": (tab, page, minute, minutes stayed).
    fn lofoten() -> Trail {
        let s = Store::open(":memory:").unwrap();
        let t = 1_800_000_000;
        let now = |tab: u64, page: &str, min: i64, stay: i64, how: How, opener: Option<i64>| {
            let url = format!("https://site.example/{page}");
            let step = Step {
                tab: TabId(tab), space: SpaceId(1), url: &url, title: page, icon: "", at: t + min * 60,
                opener, typed: how == How::Jump, in_place: false, back: how == How::Back,
            };
            let id = s.trail_step(&step).unwrap().unwrap();
            s.stay(id, stay * 60).unwrap();
            id
        };
        now(1, "search", 0, 0, How::Jump, None);
        now(1, "visit", 1, 3, How::Link, None);
        now(1, "seasons", 4, 0, How::Link, None);
        now(1, "visit", 5, 0, How::Back, None);
        let here = now(1, "getting-here", 6, 5, How::Link, None);
        now(2, "planner", 11, 3, How::Link, Some(here));
        now(2, "ferry", 14, 9, How::Link, None);
        s.trail_event(&s.last_visit(TabId(2)).unwrap().unwrap(), How::Download, "ruteplan.ics", t + 15 * 60).unwrap();
        now(1, "getting-here", 23, 0, How::Return, None);
        let stay = now(1, "stay", 24, 4, How::Link, None);
        now(3, "reine", 28, 6, How::Link, Some(stay));
        now(4, "weather", 34, 2, How::Link, Some(stay));
        s.trail_event(&s.last_visit(TabId(1)).unwrap().unwrap(), How::Closed, "", t + 36 * 60).unwrap();
        now(3, "reine", 60, 1, How::Return, None);
        now(3, "book", 61, 9, How::Link, None);
        s.trails().unwrap().remove(0)
    }

    #[test]
    fn a_trail_reads_as_the_design_draws_it() {
        let trail = lofoten();
        let map = trail.map();
        let seen: Vec<_> = map.stops.iter().map(|s| (trail.visits[s.visit].title.as_str(), s.lane, s.aside, s.mark, s.followed)).collect();
        use Mark::*;
        assert_eq!(seen, [
            ("search", 0, false, Passed, false),
            ("visit", 0, false, Read, true),
            ("seasons", 0, true, Passed, true),
            ("getting-here", 0, false, Read, true),
            ("planner", 1, false, Read, true),
            ("ferry", 1, false, Read, true),
            ("getting-here", 0, false, Ring, false),
            ("stay", 0, false, Read, true),
            ("reine", 2, false, Read, true),
            // Opened from a page you had left since: you switched to it.
            ("weather", 3, false, Read, false),
            ("reine", 2, false, Ring, false),
            ("book", 2, false, Read, true),
        ]);
        assert_eq!(map.lanes.iter().map(|l| (l.first, l.closed)).collect::<Vec<_>>(), [(0, Some(9)), (4, None), (8, None), (9, None)]);
        assert_eq!(map.stops[5].files, ["ruteplan.ics"]);
        assert_eq!(map.stops.iter().filter_map(|s| s.away).collect::<Vec<_>>(), [24 * 60]);
        assert_eq!((map.here, map.until - trail.visits[0].at), (11, 70 * 60));
        assert_eq!(trail.way_to(&map, 8), [0, 1, 3, 6, 7, 8], "past the step to the side");
        assert_eq!(trail.title(), "ferry");
    }

    #[test]
    fn going_back_last_leaves_you_on_the_page_you_went_back_to() {
        let mut trail = lofoten();
        trail.visits.truncate(4);
        let map = trail.map();
        assert_eq!((map.here, map.stops.len()), (1, 3));
        trail.visits.remove(1);
        let map = trail.map();
        assert_eq!(map.stops.len(), 3, "a way back to a page that is gone is a stop of its own");
        assert_eq!(map.here, 2);
    }
}
