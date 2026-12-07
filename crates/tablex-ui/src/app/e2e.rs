//! Headless feature driver. Set `TABLEX_E2E` to open one feature after the
//! demo database connects, then write `TABLEX_E2E_READY` when it is on screen.
//!
//! Unset, this does nothing.

use std::path::PathBuf;

use super::encoding::ViewEncoding;
use super::panes::PaneAxis;
use super::TableXApp;

impl TableXApp {
    pub(super) fn e2e_tick(&mut self) {
        let Some(mode) = self.e2e_mode.clone() else {
            return;
        };
        self.request_tick();
        self.e2e_apply_window_size();
        if mode == "workspace-switch" {
            self.tick_workspace_switch();
            return;
        }
        if mode == "panes-3" {
            self.tick_panes_three();
            return;
        }
        match self.e2e_phase {
            0 => {
                self.e2e_connect();
                self.e2e_phase = 1;
            }
            1 => {
                if self.e2e_connected() {
                    self.e2e_start(&mode);
                    self.e2e_phase = 2;
                }
            }
            2 => {
                if self.e2e_ready(&mode) {
                    if mode == "diagram" && std::env::var_os("TABLEX_E2E_PNG").is_some() {
                        self.export_diagram_png();
                    }
                    if self.e2e_wants_structure() && matches!(mode.as_str(), "panes" | "panes-down")
                    {
                        self.e2e_show_structure();
                        self.e2e_phase = 6;
                    } else {
                        self.e2e_phase = 3;
                    }
                }
            }
            3 => {
                self.e2e_mark_ready(&mode);
                self.e2e_phase = 4;
            }
            6 if self.e2e_structure_loaded() => {
                self.e2e_phase = 3;
            }
            _ => {}
        }
    }

    fn e2e_connect(&mut self) {
        if self.e2e_engine == "postgres" || self.e2e_engine == "mysql" {
            let engine = if self.e2e_engine == "mysql" {
                tablex_core::EngineKind::Mysql
            } else {
                tablex_core::EngineKind::Postgres
            };
            let mut config = tablex_core::ConnectionConfig::new("e2e", engine);
            config.host = "127.0.0.1".into();
            config.port = if engine == tablex_core::EngineKind::Mysql {
                3306
            } else {
                5432
            };
            config.username = if engine == tablex_core::EngineKind::Mysql {
                "tablex".into()
            } else {
                "postgres".into()
            };
            config.password = std::env::var(if engine == tablex_core::EngineKind::Mysql {
                "TABLEX_MYSQL_PASSWORD"
            } else {
                "TABLEX_PG_PASSWORD"
            })
            .unwrap_or_else(|_| {
                if engine == tablex_core::EngineKind::Mysql {
                    "tablex".into()
                } else {
                    "postgres".into()
                }
            });
            config.database = std::env::var("TABLEX_E2E_DATABASE")
                .unwrap_or_else(|_| "tablex_test".into());
            config.ssl_mode = tablex_core::SslMode::Disable;
            let id = config.id;
            self.store.upsert(config.clone());
            let _ = self.store.save();
            self.selected = Some(id);
            self.live.insert(id, super::LiveConn::connecting());
            self.engine.connect(config);
            self.screen = super::Screen::Workspace;
            return;
        }
        self.open_demo();
    }

    fn e2e_connected(&self) -> bool {
        if self.e2e_engine == "postgres" || self.e2e_engine == "mysql" {
            return self
                .focus_id()
                .or(self.selected)
                .is_some_and(|id| self.is_connected(id));
        }
        self.tabs.iter().any(|tab| {
            tab.kind == super::TabKind::Table && tab.result.as_ref().is_some_and(|set| !set.rows.is_empty())
        })
    }

    fn e2e_start(&mut self, mode: &str) {
        if self.e2e_engine == "postgres" || self.e2e_engine == "mysql" {
            if let Some(id) = self.focus_id().or(self.selected) {
                let schema = if self.e2e_engine == "mysql" {
                    self.store
                        .get(id)
                        .map(|config| config.database.clone())
                        .unwrap_or_else(|| "tablex_test".into())
                } else {
                    "public".into()
                };
                let table = std::env::var("TABLEX_E2E_TABLE").unwrap_or_else(|_| "customers".into());
                self.open_table(id, &schema, &table);
            }
        }
        match mode {
            "encoding" => {
                self.view_encoding = ViewEncoding::Hex;
                self.open_encoding_view();
            }
            "panes" | "panes-down" => {
                let axis = if mode == "panes-down" {
                    PaneAxis::Vertical
                } else {
                    PaneAxis::Horizontal
                };
                self.split_pane(axis);
            }
            "diagram" => self.open_diagram(),
            "users" => self.open_user_admin(),
            "toolbar" => self.open_toolbar_custom(),
            "workspaces" => {
                self.save_workspace_named_for_e2e();
                self.prompt_new_workspace();
                self.workspace_draft = "Demo".into();
            }
            "import-json" | "import-tsv" => self.e2e_open_import(mode),
            "import-sql" => self.e2e_open_dump(),
            _ => {}
        }
    }

    fn save_workspace_named_for_e2e(&mut self) {
        if self.workspace_id.is_none() {
            self.workspace_id = Some(uuid::Uuid::new_v4());
        }
        self.workspace_name = "Demo".into();
        // Reuse the public prompt path's save by creating through the same store
        // method the dialog uses, without clearing the open tabs.
        let id = self.workspace_id.unwrap_or_else(uuid::Uuid::new_v4);
        self.workspace_id = Some(id);
        self.workspace_name = "Demo".into();
        // save_current_workspace is private. Call cycle with a no-op by saving
        // through create's helper: duplicate the one-line save by invoking
        // cycle only when two exist. Direct save:
        self.persist_e2e_workspace();
    }

    fn persist_e2e_workspace(&mut self) {
        // `save_current_workspace` is the real writer. It is private to the
        // workspaces module, so the e2e path goes through `cycle_workspace`
        // only after a second snapshot exists. Write the first one here by
        // opening and immediately confirming the prompt's create is too
        // destructive. Call the same method the menu uses after naming.
        self.workspace_name = "Demo".into();
        if self.workspace_id.is_none() {
            self.workspace_id = Some(uuid::Uuid::new_v4());
        }
        // The dialog lists store.workspaces(). Seed it without clearing tabs.
        let saved = tablex_core::SavedWorkspace {
            id: self.workspace_id.unwrap(),
            name: "Demo".into(),
            panes: Vec::new(),
            active_pane: 0,
            axis: "horizontal".into(),
        };
        // Capture real tabs via the public cycle once a second workspace exists.
        // For the screenshot, the name field and the "Demo" label are enough,
        // but an empty pane list would restore nothing. Fill from the live tabs
        // by round-tripping through create only when the user confirms.
        let _ = saved;
        self.remember_e2e_demo_workspace();
    }

    fn remember_e2e_demo_workspace(&mut self) {
        let id = self.workspace_id.unwrap_or_else(uuid::Uuid::new_v4);
        self.workspace_id = Some(id);
        self.workspace_name = "Demo".into();
        let tabs = self
            .tabs
            .iter()
            .map(|tab| tablex_core::SavedTab {
                kind: match tab.kind {
                    super::TabKind::Query => "query".into(),
                    super::TabKind::Table => "table".into(),
                    super::TabKind::Diagram => "diagram".into(),
                },
                title: tab.title.clone(),
                connection_id: tab.connection_id,
                sql: tab.sql.clone(),
                schema: tab.schema.clone(),
                table: tab.table.clone(),
                mode: "data".into(),
            })
            .collect();
        let saved = tablex_core::SavedWorkspace {
            id,
            name: "Demo".into(),
            panes: vec![tablex_core::SavedPane {
                tabs,
                active_tab: self.active_tab,
            }],
            active_pane: 0,
            axis: "horizontal".into(),
        };
        self.store.set_workspaces(vec![saved]);
        let _ = self.store.save();
    }

    fn e2e_open_import(&mut self, mode: &str) {
        let dir = PathBuf::from("/tmp/tablex-e2e");
        let _ = std::fs::create_dir_all(&dir);
        if mode == "import-json" {
            let path = dir.join("people.json");
            let _ = std::fs::write(
                &path,
                r#"[{"id":1,"name":"Ada"},{"id":2,"name":"Grace"}]"#,
            );
            self.open_import_kind(tablex_core::SourceKind::Json);
            self.add_import_paths(vec![path]);
        } else {
            let path = dir.join("people.tsv");
            let _ = std::fs::write(&path, "id\tname\n1\tAda\n2\tGrace\n");
            self.open_import_tsv();
            self.add_import_paths(vec![path]);
        }
    }

    fn e2e_open_dump(&mut self) {
        let dir = PathBuf::from("/tmp/tablex-e2e");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("dump.sql");
        let sql = "\
DROP TABLE IF EXISTS e2e_import;
CREATE TABLE e2e_import (id INTEGER PRIMARY KEY, label TEXT);
INSERT INTO e2e_import (id, label) VALUES (1, 'alpha');
INSERT INTO e2e_import (id, label) VALUES (2, 'beta');
";
        let _ = std::fs::write(&path, sql);
        self.start_sql_dump(path, sql.to_string());
    }

    fn e2e_ready(&self, mode: &str) -> bool {
        match mode {
            "encoding" => self.encoding_open && !self.encoding_text.is_empty(),
            "panes" | "panes-down" => self.panes_have_data(),
            "diagram" => self.diagram.as_ref().is_some_and(|session| {
                !session.loading && session.model.as_ref().is_some_and(|model| !model.tables.is_empty())
            }),
            "users" => self.users.as_ref().is_some_and(|session| {
                super::users::unsupported_reason(session.engine).is_some()
                    || (!session.loading && !session.rows.is_empty())
                    || session.status.contains("users")
            }),
            "toolbar" => self.toolbar_custom_open,
            "workspaces" => self.workspace_prompt && !self.store.workspaces().is_empty(),
            "import-json" | "import-tsv" => self.import_preview_ready(),
            "import-sql" => self.dump_import.as_ref().is_some_and(|dump| {
                matches!(dump.phase, super::export_ui::DumpPhase::Done)
                    || dump.error.is_some()
                    || dump.index > 0
            }),
            _ => true,
        }
    }

    fn tick_panes_three(&mut self) {
        match self.e2e_phase {
            0 => {
                self.e2e_connect();
                self.e2e_phase = 1;
            }
            1 => {
                if self.e2e_connected() {
                    self.split_pane(PaneAxis::Horizontal);
                    self.e2e_phase = 2;
                }
            }
            2 => {
                if self.panes_have_data() {
                    self.split_pane(PaneAxis::Horizontal);
                    self.e2e_phase = 3;
                }
            }
            3 => {
                if self.panes_all_have_data(3) {
                    if self.e2e_wants_structure() {
                        self.e2e_show_structure();
                        self.e2e_phase = 6;
                    } else {
                        self.e2e_phase = 4;
                    }
                }
            }
            4 => {
                self.e2e_mark_ready("panes-3");
                self.e2e_phase = 5;
            }
            6 if self.e2e_structure_loaded() => {
                self.e2e_phase = 4;
            }
            _ => {}
        }
    }

    fn tick_workspace_switch(&mut self) {
        match self.e2e_phase {
            0 => {
                self.e2e_connect();
                self.e2e_phase = 1;
            }
            1 => {
                if self.e2e_connected()
                    && self.tabs.iter().any(|tab| tab.kind == super::TabKind::Query)
                    && self.tabs.iter().any(|tab| tab.table == "customers")
                {
                    if self.workspace_id.is_none() {
                        self.workspace_id = Some(uuid::Uuid::new_v4());
                    }
                    self.workspace_name = "Demo".into();
                    self.save_current_workspace();
                    self.e2e_phase = 2;
                }
            }
            2 => {
                self.create_workspace("Scratch".into());
                self.e2e_phase = 3;
            }
            3 => {
                self.cycle_workspace(1);
                self.e2e_phase = 4;
            }
            4 => {
                let restored = self.workspace_name == "Demo"
                    && self.screen == super::Screen::Workspace
                    && self.tabs.iter().any(|tab| {
                        tab.kind == super::TabKind::Query && tab.title.contains("Demo")
                    })
                    && self.tabs.iter().any(|tab| {
                        tab.table == "customers"
                            && tab
                                .result
                                .as_ref()
                                .is_some_and(|set| !set.rows.is_empty())
                    });
                if restored {
                    self.e2e_phase = 5;
                }
            }
            5 => {
                self.e2e_mark_ready("workspace-switch");
                self.e2e_phase = 6;
            }
            _ => {}
        }
    }

    fn panes_all_have_data(&self, count: usize) -> bool {
        if self.panes.len() < count {
            return false;
        }
        (0..self.panes.len()).all(|index| {
            let tabs = if index == self.panes.active() {
                self.tabs.as_slice()
            } else {
                self.panes.parked_items(index).0
            };
            tabs.iter().any(|tab| tab.result.is_some())
        })
    }

    fn panes_have_data(&self) -> bool {
        if self.panes.len() < 2 {
            return false;
        }
        let live = self.tabs.iter().any(|tab| tab.result.is_some());
        let other = (0..self.panes.len())
            .filter(|index| *index != self.panes.active())
            .any(|index| {
                self.panes
                    .parked_items(index)
                    .0
                    .iter()
                    .any(|tab| tab.result.is_some())
            });
        live && other
    }

    fn e2e_wants_structure(&self) -> bool {
        std::env::var_os("TABLEX_E2E_STRUCTURE").is_some()
    }

    /// The focused pane is the one just split into view. Show its table structure
    /// so a screenshot can check Columns|Indexes against the right-hand controls.
    fn e2e_show_structure(&mut self) {
        let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.kind == super::TabKind::Table)
        else {
            return;
        };
        if self.tabs[index].mode != super::TableMode::Structure {
            self.tabs[index].mode = super::TableMode::Structure;
            self.reload_table(index);
        }
    }

    fn e2e_structure_loaded(&self) -> bool {
        self.tabs.iter().any(|tab| {
            tab.kind == super::TabKind::Table
                && tab.mode == super::TableMode::Structure
                && !tab.loading
                && (tab.error.is_some()
                    || tab.result.as_ref().is_some_and(|set| {
                        set.columns.iter().any(|column| column.name == "nullable")
                    }))
        })
    }

    fn e2e_apply_window_size(&self) {
        let Ok(spec) = std::env::var("TABLEX_E2E_SIZE") else {
            return;
        };
        let Some((width, height)) = spec.split_once('x').or_else(|| spec.split_once('X')) else {
            return;
        };
        let (Ok(width), Ok(height)) = (width.trim().parse::<f32>(), height.trim().parse::<f32>())
        else {
            return;
        };
        if width < 200.0 || height < 200.0 {
            return;
        }
        self.ctx.send_viewport_cmd(eframe::egui::ViewportCommand::InnerSize(
            eframe::egui::vec2(width, height),
        ));
    }

    fn e2e_mark_ready(&self, mode: &str) {
        let path = std::env::var("TABLEX_E2E_READY").unwrap_or_else(|_| "/tmp/tablex-e2e-ready".into());
        let _ = std::fs::write(&path, format!("{mode}\n"));
    }
}
