// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What can be computed of a project in which something is wrong, or that a later version has written (docs/DESIGN.md §11.2),
//! and how much each thing that is wrong or unknown weighs.

use mutos_graph::{Id, Kinds, Weight};
use mutos_timeline::Maps;

use crate::numbers::Numbers;
use crate::project::{Problem, Project, Refused, refused_by};
use crate::settings::names;

/// What can be computed of a project.
#[derive(Debug)]
pub struct Rest<'a> {
    /// The graph without what is left out of it. Why, `aside` tells here.
    pub graph: mutos_graph::Rest<'a>,
    /// The maps of the timeline, without those of guides in which something is wrong.
    pub maps: Maps,
    /// The numbers of the lanes that cannot be heard as they should be, of the nodes of lanes that are not there, and of those of
    /// which nothing tells by which guide they go, in order. A node of a definition is silent at all instances of that.
    pub silent: Vec<Id>,
    /// Why something is left out: what is wrong or unknown, each with what it weighs.
    pub aside: Vec<(Weight, Problem)>,
}

impl Project {
    /// What can be computed of the project, whatever is wrong with parts of it or unknown.
    ///
    /// # Errors
    ///
    /// Where a problem concerns all of it, as signals that go round for ever do, or a number that comes twice: that and all
    /// others. Or where there is no memory for the rest.
    pub fn rest(&self, kinds: &dyn Kinds) -> Result<Rest<'_>, Refused> {
        let is_heavy = |aside: &[(Weight, Problem)]| aside.iter().any(|(weight, _)| *weight == Weight::Whole);
        match self.look(kinds)? {
            Looked::Part(rest) if !is_heavy(&rest.aside) => Ok(rest),
            looked => Err(refused_by(looked.aside())),
        }
    }

    /// How much of the project something keeps from being computed. What refers to a thing that a later version knows, or whose
    /// file is missing, is unknown and not wrong.
    #[must_use]
    pub fn weight(&self, problem: &Problem) -> Weight {
        let (weight, missing) = match problem {
            Problem::Graph(problem) => (problem.what.weight(), self.graph.missing(problem)),
            Problem::Timeline(problem) => (problem.weight(), self.timeline.missing(problem)),
            Problem::Lane(id) => (Weight::Part, Some(*id)),
            Problem::Number(_) => (Weight::Whole, None),
            Problem::Setting(_) => (Weight::Part, None),
            Problem::UnknownSetting(_) | Problem::UnknownValue(_) => (Weight::Unknown, None),
        };
        if missing.is_some_and(|id| self.beyond.get(&id).is_some()) {
            Weight::Unknown
        } else {
            weight
        }
    }

    /// All that is wrong or unknown, that which hides behind something else included, each with what it weighs.
    pub(crate) fn wrong(&self, kinds: &dyn Kinds) -> Result<Vec<(Weight, Problem)>, Refused> {
        self.look(kinds).map(Looked::aside)
    }

    fn look(&self, kinds: &dyn Kinds) -> Result<Looked<'_>, Refused> {
        let mut aside = Vec::new();
        let mut put = |problem| {
            aside.try_reserve(1)?;
            aside.push((self.weight(&problem), problem));
            Ok::<_, Refused>(())
        };
        let mut graph = match self.graph.rest(&self.kinds(kinds)) {
            Err(mutos_graph::Refusal::Memory(_)) => return Err(Refused::Memory),
            Err(mutos_graph::Refusal::Problems(problems)) => Err(problems),
            Ok(rest) => Ok(rest),
        };
        let problems = graph.as_mut().map_or_else(|problems| problems, |rest| &mut rest.aside);
        let mut problems = std::mem::take(problems).into_iter();
        problems.try_for_each(|problem| put(Problem::Graph(problem)))?;
        let mut timeline = match self.timeline.rest() {
            Err(mutos_timeline::Refusal::Memory) => return Err(Refused::Memory),
            Err(mutos_timeline::Refusal::Problems(problems)) => Err(problems),
            Ok(heard) => Ok(heard),
        };
        let problems = timeline
            .as_mut()
            .map_or_else(|problems| problems, |heard| &mut heard.aside);
        let mut problems = std::mem::take(problems).into_iter();
        problems.try_for_each(|problem| put(Problem::Timeline(problem)))?;
        let unpaired = self.unpaired()?;
        unpaired.iter().try_for_each(|id| put(Problem::Lane(*id)))?;
        Numbers::of(self)?
            .shared()
            .try_for_each(|id| put(Problem::Number(id)))?;
        self.wrong_settings(names(self.settings.entries()))?
            .into_iter()
            .try_for_each(&mut put)?;
        let (Ok(graph), Ok(heard)) = (graph, timeline) else {
            return Ok(Looked::Nothing(aside));
        };
        let (maps, mut silent) = (heard.maps, heard.silent);
        let lost = aside.iter().filter_map(|(_, problem)| match problem {
            Problem::Graph(problem) => problem.what.unguided(),
            _ => None,
        });
        silent.try_reserve(unpaired.len() + lost.clone().count())?;
        silent.extend(unpaired);
        silent.extend(lost);
        silent.sort_unstable();
        silent.dedup();
        Ok(Looked::Part(Rest {
            graph,
            maps,
            silent,
            aside,
        }))
    }
}

/// What is found where a project is looked at.
enum Looked<'a> {
    /// What can be computed, unless one of the reasons why something is left out concerns all.
    Part(Rest<'a>),
    /// Nothing can be, for what these tell.
    Nothing(Vec<(Weight, Problem)>),
}

impl Looked<'_> {
    fn aside(self) -> Vec<(Weight, Problem)> {
        match self {
            Self::Part(rest) => rest.aside,
            Self::Nothing(aside) => aside,
        }
    }
}
