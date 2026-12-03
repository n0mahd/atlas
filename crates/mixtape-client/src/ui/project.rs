//! Project skills on this machine: the checkouts found under `project_roots`, each skill's
//! `SKILL.md` edited here and committed in the checkout ([`crate::projects`]).

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::page::Frame;
use super::{Ui, failed};
use crate::config::Config;
use crate::projects::{self, Checkout, Saved};

#[derive(Template)]
#[template(path = "ui/projects.html")]
pub(crate) struct ProjectsPage {
    pub page: Frame,
    pub checkouts: Vec<Checkout>,
    pub roots: String,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Done {
    #[serde(default)]
    saved: String,
    #[serde(default)]
    unchanged: String,
}

pub(crate) async fn list(State(ui): State<Ui>, Query(q): Query<Done>) -> Response {
    let mut page = Frame::new(&ui, "projects", "Projects");
    let short = q.saved.bytes().all(|b| b.is_ascii_hexdigit()) && q.saved.len() <= 12;
    if !q.saved.is_empty() && short {
        page.notice = format!(
            "Committed as {} in the project's checkout. Push it when you're ready.",
            q.saved
        );
    } else if !q.unchanged.is_empty() {
        "Nothing changed, so nothing was committed.".clone_into(&mut page.notice);
    }
    let paths = ui.paths.clone();
    let found = tokio::task::spawn_blocking(move || {
        let config = Config::load(&paths.config).ok()?;
        let roots = config.project_roots.join(", ");
        Some((projects::found(&paths, &config), roots, config))
    })
    .await;
    let Ok(found) = found else { return failed() };
    let (checkouts, roots) = match found {
        Some((c, r, config)) => {
            page.set_machine(&config);
            (c, r)
        }
        None => (Vec::new(), String::new()),
    };
    match (ProjectsPage {
        page,
        checkouts,
        roots,
    })
    .render()
    {
        Ok(html) => Html(html).into_response(),
        Err(_) => failed(),
    }
}

#[derive(Template)]
#[template(path = "ui/project_skill.html")]
pub(crate) struct EditPage {
    pub page: Frame,
    pub shown: String,
    pub text: String,
    pub base: String,
    pub error: String,
}

fn edit_page(
    ui: &Ui,
    title: &str,
    shown: String,
    text: String,
    base: String,
    error: String,
) -> Response {
    let mut page = Frame::new(ui, "projects", title);
    if let Ok(c) = Config::load(&ui.paths.config) {
        page.set_machine(&c);
    }
    page.back = Some(format!("{}projects", ui.gate.base()));
    match (EditPage {
        page,
        shown,
        text,
        base,
        error,
    })
    .render()
    {
        Ok(html) => Html(html).into_response(),
        Err(_) => failed(),
    }
}

pub(crate) async fn open(
    State(ui): State<Ui>,
    Path((project, skill)): Path<(String, String)>,
) -> Response {
    let paths = ui.paths.clone();
    let (p, s) = (project.clone(), skill.clone());
    let opened = tokio::task::spawn_blocking(move || {
        let config = Config::load(&paths.config)?;
        projects::open(&paths, &config, &p, &s)
    })
    .await;
    match opened {
        Ok(Ok(o)) => edit_page(&ui, &skill, o.shown, o.text, o.base, String::new()),
        Ok(Err(why)) => (
            StatusCode::NOT_FOUND,
            Html(super::message_page(&ui, "Not found", &why)),
        )
            .into_response(),
        Err(_) => failed(),
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct SaveForm {
    #[serde(default)]
    csrf: String,
    #[serde(default)]
    base: String,
    #[serde(default)]
    text: String,
}

pub(crate) async fn save(
    State(ui): State<Ui>,
    Path((project, skill)): Path<(String, String)>,
    Form(f): Form<SaveForm>,
) -> Response {
    if !ui.gate.csrf_ok(&f.csrf) {
        return (
            StatusCode::FORBIDDEN,
            "Changes are accepted only from Local Mixtape's own page.\n",
        )
            .into_response();
    }
    let paths = ui.paths.clone();
    let (p, s, text, base) = (
        project.clone(),
        skill.clone(),
        f.text.clone(),
        f.base.clone(),
    );
    let saved = tokio::task::spawn_blocking(move || {
        let config = Config::load(&paths.config).map_err(|e| (String::new(), e))?;
        let shown =
            projects::open(&paths, &config, &p, &s).map_or_else(|_| String::new(), |o| o.shown);
        projects::save(&paths, &config, &p, &s, &text, &base).map_err(|e| (shown, e))
    })
    .await;
    let base_url = ui.gate.base();
    match saved {
        Ok(Ok(Saved::Committed(sha))) => {
            Redirect::to(&format!("{base_url}projects?saved={sha}")).into_response()
        }
        Ok(Ok(Saved::Unchanged)) => {
            Redirect::to(&format!("{base_url}projects?unchanged=1")).into_response()
        }
        Ok(Err((shown, why))) => edit_page(&ui, &skill, shown, f.text, f.base, why),
        Err(_) => failed(),
    }
}
