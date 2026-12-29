//! Music Assistant catalog in the output popover.
use api::AssistantRow;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, px,
};
use store::Link;

pub(super) struct Library {
    input: Entity<InputState>,
    open: bool,
    rows: Vec<AssistantRow>,
    queue: Option<AssistantRow>,
    notice: String,
    page: Vec<String>,
    busy: bool,
    monitor: Option<gpui_kit::Task<()>>,
}

impl Library {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            input: cx.new(|cx| InputState::new(window, cx).placeholder("Search Music Assistant")),
            open: false,
            rows: vec![],
            queue: None,
            notice: String::new(),
            page: vec![],
            busy: false,
            monitor: None,
        }
    }
    fn request(&mut self, words: Vec<String>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.notice = "Loading…".into();
        let list = matches!(words[0].as_str(), "library" | "search" | "queues" | "queue");
        if list {
            self.page = words.clone();
        }
        let refresh = matches!(words[0].as_str(), "favorite" | "unfavorite");
        let call =
            Link::global(cx).call(move |api| async move { api.music_assistant(words).await });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(rows) if list => {
                        this.notice = if rows.is_empty() {
                            "No results".into()
                        } else {
                            String::new()
                        };
                        this.rows = rows;
                    }
                    Ok(_) if refresh => this.request(this.page.clone(), cx),
                    Ok(_) => this.notice = "Sent to Music Assistant".into(),
                    Err(error) => this.notice = store::human(&error).to_string(),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for Library {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = v_flex().gap_1().child(
            Button::new("ma-toggle")
                .ghost()
                .label("Music Assistant")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open = !this.open;
                    if this.open {
                        this.request(vec!["queues".into()], cx);
                        let link = Link::global(cx).clone();
                        this.monitor = Some(cx.spawn(async move |weak, cx| {
                            let mut revision = String::from("0");
                            loop {
                                let last = revision.clone();
                                let Ok(changes) = link
                                    .call(move |api| async move {
                                        api.music_assistant(vec!["changes".into(), last]).await
                                    })
                                    .await
                                else {
                                    break;
                                };
                                let Some(event) = changes.first() else { break };
                                if revision == event.reference {
                                    continue;
                                }
                                revision = event.reference.clone();
                                if weak
                                    .update(cx, |this, cx| {
                                        let queue = this
                                            .page
                                            .first()
                                            .is_some_and(|p| p == "queue" || p == "queues");
                                        if queue == (event.kind == "queue")
                                            && !this.page.is_empty()
                                            && !this.busy
                                        {
                                            this.request(this.page.clone(), cx);
                                        }
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        }));
                    } else {
                        this.monitor = None;
                    }
                    cx.notify();
                })),
        );
        if !self.open {
            return panel;
        }
        let owner = cx.entity().downgrade();
        let button = |id: String, label: String, words: Vec<String>| {
            let owner = owner.clone();
            Button::new(gpui_kit::SharedString::from(id))
                .ghost()
                .xsmall()
                .label(label)
                .on_click(move |_, _, cx| {
                    owner
                        .update(cx, |this, cx| this.request(words.clone(), cx))
                        .ok();
                })
        };
        let queue = self
            .queue
            .as_ref()
            .map(|q| q.reference.clone())
            .unwrap_or_default();
        panel = panel.child(button(
            "ma-player".into(),
            self.queue
                .as_ref()
                .map(|q| q.title.clone())
                .unwrap_or_else(|| "Select player".into()),
            vec!["queues".into()],
        ));
        if !queue.is_empty() {
            panel = panel.child(
                h_flex().children(["play", "pause", "next", "queue"].map(|cmd| {
                    button(
                        format!("ma-{cmd}"),
                        cmd.into(),
                        vec![cmd.into(), queue.clone()],
                    )
                })),
            );
        }
        panel = panel
            .child(components::SearchField::new(&self.input).cleanable(true))
            .child(
                Button::new("ma-search")
                    .ghost()
                    .xsmall()
                    .label("Search")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let query = this.input.read(cx).value().to_string();
                        if !query.trim().is_empty() {
                            this.request(vec!["search".into(), query], cx);
                        }
                    })),
            );
        for kinds in [
            &["tracks", "albums", "artists"][..],
            &["playlists", "radios"][..],
        ] {
            panel = panel.child(h_flex().children(kinds.iter().map(|kind| {
                button(
                    format!("ma-{kind}"),
                    kind.to_string(),
                    vec!["library".into(), kind.to_string(), "0".into()],
                )
            })));
        }
        panel = panel.child(div().text_xs().child(self.notice.clone()));
        let mut list = v_flex().id("ma-items").max_h(px(240.)).overflow_y_scroll();
        for (i, row) in self.rows.iter().enumerate() {
            let mut item = v_flex()
                .p_1()
                .child(div().text_sm().child(row.title.clone()))
                .child(div().text_xs().child(row.detail.clone()));
            if row.kind == "queue" {
                let target = row.clone();
                item = item.child(
                    Button::new(("ma-select", i))
                        .ghost()
                        .xsmall()
                        .label("Select")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.queue = Some(target.clone());
                            this.request(vec!["library".into(), "tracks".into(), "0".into()], cx);
                        })),
                );
            } else {
                let mut actions = h_flex();
                if !queue.is_empty() {
                    for cmd in ["play", "append"] {
                        actions = actions.child(button(
                            format!("ma-{cmd}-{i}"),
                            cmd.into(),
                            vec![cmd.into(), queue.clone(), row.reference.clone()],
                        ));
                    }
                }
                if !row.favorite || !row.library_id.is_empty() {
                    let words = if row.favorite {
                        vec![
                            "unfavorite".into(),
                            row.kind.clone(),
                            row.library_id.clone(),
                        ]
                    } else {
                        vec!["favorite".into(), row.reference.clone()]
                    };
                    actions = actions.child(button(
                        format!("ma-fav-{i}"),
                        if row.favorite {
                            "Unfavorite"
                        } else {
                            "Favorite"
                        }
                        .into(),
                        words,
                    ));
                }
                item = item.child(actions);
            }
            list = list.child(item);
        }
        panel = panel.child(list);
        if self.page.first().is_some_and(|p| p == "library") {
            let offset = self.page[2].parse::<u32>().unwrap_or_default();
            if offset > 0 {
                panel = panel.child(button(
                    "ma-back".into(),
                    "Previous page".into(),
                    vec![
                        "library".into(),
                        self.page[1].clone(),
                        offset.saturating_sub(100).to_string(),
                    ],
                ));
            }
            if !self.rows.is_empty() {
                panel = panel.child(button(
                    "ma-more".into(),
                    "Next page".into(),
                    vec![
                        "library".into(),
                        self.page[1].clone(),
                        (offset + 100).to_string(),
                    ],
                ));
            }
        }
        panel
    }
}
