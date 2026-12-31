//! Requests from the menu, the lobby and leaving or joining a flight.

use sortie_render::Renderer;

use super::{Game, Launch, Next, Pending};
use crate::AppError;
use crate::menu::{Command, Page};
use crate::online::Event;

impl Game {
    pub(super) fn map_of(&self, launch: Launch) -> Option<usize> {
        match launch {
            Launch::Mission(i) | Launch::Campaign(i) | Launch::Lesson { mission: i, .. } => {
                let id = &self.missions.get(i)?.desc.theatre;
                let found = self.maps.iter().position(|m| m.id == *id);
                if found.is_none() {
                    tracing::error!("the mission's map `{id}` is not installed");
                }
                found
            }
            Launch::Online => {
                let id = &self.lobby.map()?.theatre;
                self.maps.iter().position(|m| m.id == *id)
            }
            Launch::Free { map, .. } => (map < self.maps.len()).then_some(map),
        }
    }

    /// Starts a flight chosen in the menus: at once if its map is in memory,
    /// otherwise behind a loading card.
    pub(super) fn request(
        &mut self,
        launch: Launch,
        renderer: &mut Renderer,
    ) -> Result<(), AppError> {
        if self.is_barred(launch) {
            return Ok(());
        }
        let Some(map) = self.map_of(launch) else {
            return Ok(());
        };
        if self.terrain.as_ref().map(|(i, _)| *i) == Some(map) {
            return self.start(launch, renderer);
        }
        self.load_behind_card(Next::Launch(launch), map);
        Ok(())
    }

    pub(super) fn load_behind_card(&mut self, next: Next, map: usize) {
        let id = self.maps[map].id.clone();
        self.menu.select_map(&self.maps, &id);
        self.menu.open(Page::Loading);
        self.pending = Some(Pending { next, shown: false });
    }

    /// Loads a requested map at once, for when something else covers the wait.
    pub fn load_pending(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        if let Some(p) = &mut self.pending {
            p.shown = true;
        }
        self.start_pending(renderer)
    }

    /// Hosts a game, or joins the one at `address`, as the command line asks.
    pub fn go_online(&mut self, address: Option<&str>) {
        let command = match address {
            None => Command::HostGame,
            Some(a) => {
                a.clone_into(&mut self.settings.online.address);
                Command::JoinAddress
            }
        };
        self.enter_lobby(command);
    }

    pub(super) fn enter_lobby(&mut self, command: Command) {
        if self.spec.flies_alone() {
            // That page says why.
            self.menu.show(Page::Main);
            self.menu.open(Page::Online);
            return;
        }
        let online = &self.settings.online;
        match command {
            Command::HostGame => {
                let mut rules = online.clone();
                let map = self.maps.iter().find(|m| m.id == rules.map);
                if map.is_some_and(|m| m.airfield.is_none()) {
                    // The menu says so where the start is chosen.
                    rules.start = sortie_net::protocol::Start::Air;
                }
                self.lobby
                    .host(&self.data_dir, &rules, self.settings.pilot.wind);
            }
            Command::Join { address, theatre } => {
                self.lobby
                    .join(&self.data_dir, address, &theatre, &online.name);
            }
            Command::JoinAddress => self.lobby.join_address(&online.address),
            _ => return,
        }
        self.menu.show(Page::Main);
        self.menu.open(Page::Online);
        if self.lobby.active() {
            self.menu.open(Page::Joining);
        }
    }

    /// Keeps the connection and the list of servers going. Call every frame.
    pub fn poll_online(&mut self, renderer: &mut Renderer, dt_s: f64) -> Result<(), AppError> {
        let looking = self.menu.page() == Some(Page::Online);
        self.lobby.browse(looking);
        let event = self
            .lobby
            .poll(&self.data_dir, &self.settings.online.name, dt_s);
        match event {
            None => {}
            Some(Event::Load(id)) => match self.map_of(Launch::Online) {
                Some(map) => self.load_behind_card(Next::Launch(Launch::Online), map),
                None => tracing::error!("the server's map `{id}` is not installed"),
            },
            Some(Event::Over) => {
                self.pending = None;
                self.leave_flight();
                self.menu.open(Page::Online);
            }
        }
        self.change_jet(renderer)?;
        self.dress(renderer);
        Ok(())
    }

    pub(super) fn leave_flight(&mut self) {
        self.log_flight();
        self.flight = None;
        self.menu.show(Page::Main);
    }

    /// Whether the flight in progress is an online game.
    pub(super) fn flies_online(&self) -> bool {
        self.flight
            .as_ref()
            .is_some_and(|f| f.launch == Launch::Online)
    }

    /// Loads a requested map once the player has seen the loading card.
    pub fn start_pending(&mut self, renderer: &mut Renderer) -> Result<(), AppError> {
        match self.pending.take() {
            Some(p) if p.shown => match p.next {
                Next::Launch(l) => self.start(l, renderer),
                Next::Film => self.start_film(renderer),
                Next::SavedFilm(i) => self.start_saved_film(i, renderer),
                Next::EndFilm => {
                    self.end_film();
                    Ok(())
                }
            },
            Some(p) => {
                self.pending = Some(Pending { shown: true, ..p });
                Ok(())
            }
            None => Ok(()),
        }
    }
}
