use crate::{
    components::icons::{DynamicIcon, StaticIcon, icon},
    config::{CustomModuleDef, RegexCfg},
    theme::{card_style, surface_border, use_theme},
    utils::launcher::execute_command,
};
use iced::widget::canvas;
use iced::{
    Color, Element, Length, Subscription, Theme,
    stream::channel,
    widget::{Column, Space, Stack, Text, row, text, tooltip},
};
use iced::{
    mouse::Cursor,
    widget::{
        canvas::{Cache, Geometry, Path, Program},
        container,
    },
};
use log::{error, info, warn};
use serde::Deserialize;
use std::{collections::HashMap, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
};

#[derive(Debug, Clone)]
pub struct Custom {
    pub config: CustomModuleDef,
    data: CustomListenData,
    /// `config.colors` parsed once at construction; invalid entries were dropped with a warning
    colors: Vec<(RegexCfg, Color)>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CustomListenData {
    pub alt: String,
    pub text: Option<String>,
    /// text shown in a tooltip on hover; `\n` starts a new line
    #[serde(default)]
    pub tooltip: Option<String>,
    /// colour (`#rrggbb`) overriding the configured `colors` entries
    #[serde(default)]
    pub color: Option<String>,
}

/// Parses a strict `#rrggbb` colour. Anything else yields `None`.
pub fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(Color::from_rgb8(channel(0)?, channel(2)?, channel(4)?))
}

/// Parses the `colors` map once, keeping only valid entries.
fn parse_config_colors(colors: Option<&HashMap<RegexCfg, String>>) -> Vec<(RegexCfg, Color)> {
    colors
        .into_iter()
        .flatten()
        .filter_map(|(re, raw)| match parse_hex_color(raw) {
            Some(color) => Some((re.clone(), color)),
            None => {
                warn!(
                    "custom module: ignoring colour {raw:?} for /{}/, expected #rrggbb",
                    re.as_str()
                );
                None
            }
        })
        .collect()
}

/// Colour precedence: the feed's `color` (if valid), else the first `colors`
/// entry whose regex matches `alt`, else `None` (the theme default).
pub fn resolve_color(
    feed_color: Option<&str>,
    colors: &[(RegexCfg, Color)],
    alt: &str,
) -> Option<Color> {
    feed_color.and_then(parse_hex_color).or_else(|| {
        colors
            .iter()
            .find(|(re, _)| re.is_match(alt))
            .map(|(_, c)| *c)
    })
}

/// Drops a feed colour that is not `#rrggbb`, logging why.
fn checked_feed_color(raw: Option<String>) -> Option<String> {
    raw.filter(|value| {
        let valid = parse_hex_color(value).is_some();
        if !valid {
            warn!("custom module: ignoring feed colour {value:?}, expected #rrggbb");
        }
        valid
    })
}

fn tint<'a>(element: Text<'a>, color: Option<Color>) -> Text<'a> {
    match color {
        Some(color) => element.color(color),
        None => element,
    }
}

/// Tooltip card styled like the menu cards: one text line per `\n`-separated line.
fn tooltip_bubble<'a>(tip: &str) -> Element<'a, Message> {
    let (space, radius) = use_theme(|theme| (theme.space, theme.radius));
    let lines = tip
        .lines()
        .map(|line| text(line.to_string()).into())
        .collect::<Vec<Element<'a, Message>>>();

    container(Column::with_children(lines).spacing(space.xxs))
        .padding([space.xs, space.sm])
        .style(move |theme: &Theme| {
            let mut style = card_style(radius.md)(theme);
            style.border = surface_border(theme, radius.md);
            style.text_color = Some(theme.palette().text);
            style
        })
        .into()
}

#[derive(Debug, Clone)]
pub enum Message {
    LaunchCommand,
    LaunchRightClickCommand,
    LaunchMiddleClickCommand,
    LaunchScrollUpCommand,
    LaunchScrollDownCommand,
    Update(CustomListenData),
}

// Define a struct for the canvas program
#[derive(Debug, Clone, Copy, Default)]
struct AlertIndicator;

impl<Message> Program<Message> for AlertIndicator {
    type State = Cache;

    fn draw(
        &self,
        cache: &Self::State,
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _cursor: Cursor,
    ) -> Vec<Geometry> {
        let geometry = cache.draw(renderer, bounds.size(), |frame| {
            let center = frame.center();
            // Use a smaller radius so the circle doesn't touch the canvas edges
            let radius = 2.0; // Creates a 4px diameter circle
            let circle = Path::circle(center, radius);
            frame.fill(&circle, theme.palette().danger);
        });

        vec![geometry]
    }
}

impl Custom {
    pub fn new(config: CustomModuleDef) -> Self {
        Self {
            colors: parse_config_colors(config.colors.as_ref()),
            config,
            data: CustomListenData::default(),
        }
    }

    /// Builds the module for a reloaded config. The `listen_cmd` subscription is
    /// keyed on `(name, listen_cmd)`, so when both are unchanged the running
    /// process is kept and will not reprint: carry its last payload over.
    pub fn reconfigure(previous: Option<Self>, config: CustomModuleDef) -> Self {
        let data = previous
            .filter(|prev| {
                prev.config.name == config.name && prev.config.listen_cmd == config.listen_cmd
            })
            .map(|prev| prev.data)
            .unwrap_or_default();

        Self {
            colors: parse_config_colors(config.colors.as_ref()),
            config,
            data,
        }
    }

    pub fn module_type(&self) -> crate::config::CustomModuleType {
        self.config.r#type
    }

    #[cfg(test)]
    pub(crate) fn data(&self) -> &CustomListenData {
        &self.data
    }

    pub fn update(&mut self, msg: Message) {
        match msg {
            Message::LaunchCommand => {
                if let Some(cmd) = &self.config.command {
                    execute_command(cmd);
                }
            }
            Message::LaunchRightClickCommand => {
                if let Some(cmd) = &self.config.on_right_click {
                    execute_command(cmd);
                }
            }
            Message::LaunchMiddleClickCommand => {
                if let Some(cmd) = &self.config.on_middle_click {
                    execute_command(cmd);
                }
            }
            Message::LaunchScrollUpCommand => {
                if let Some(cmd) = &self.config.on_scroll_up {
                    execute_command(cmd);
                }
            }
            Message::LaunchScrollDownCommand => {
                if let Some(cmd) = &self.config.on_scroll_down {
                    execute_command(cmd);
                }
            }
            Message::Update(mut data) => {
                data.color = checked_feed_color(data.color.take());
                self.data = data;
            }
        }
    }

    pub fn view(&'_ self) -> Element<'_, Message> {
        let content = self.content();
        match self
            .data
            .tooltip
            .as_deref()
            .filter(|tip| !tip.trim().is_empty())
        {
            Some(tip) => tooltip(content, tooltip_bubble(tip), tooltip::Position::Bottom).into(),
            None => content,
        }
    }

    fn content(&'_ self) -> Element<'_, Message> {
        let space = use_theme(|theme| theme.space);
        let color = resolve_color(self.data.color.as_deref(), &self.colors, &self.data.alt);
        match self.config.r#type {
            crate::config::CustomModuleType::Text => self
                .data
                .text
                .as_ref()
                .and_then(|text_content| {
                    if !text_content.is_empty() {
                        Some(tint(text(text_content.clone()), color).into())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| Space::new().width(Length::Shrink).into()),
            crate::config::CustomModuleType::Button => {
                let mut icon_element = self.config.icon.as_ref().map_or_else(
                    || icon(StaticIcon::None),
                    |text| icon(DynamicIcon(text.clone())),
                );

                if let Some(icons_map) = &self.config.icons {
                    for (re, icon_str) in icons_map {
                        if re.is_match(&self.data.alt) {
                            icon_element = icon(DynamicIcon(icon_str.clone()));
                            break; // Use the first match
                        }
                    }
                }

                let icon_element = tint(icon_element, color);

                // Wrap the icon in a container to apply padding
                let padded_icon_container = container(icon_element).padding([0, 1]);

                let show_alert = self
                    .config
                    .alert
                    .as_ref()
                    .is_some_and(|re| re.is_match(&self.data.alt));

                let icon_with_alert = if show_alert {
                    let alert_canvas = canvas(AlertIndicator)
                        .width(Length::Fixed(space.xs)) // Size of the dot
                        .height(Length::Fixed(space.xs));

                    // Container to position the dot at the top-right
                    let alert_indicator_container = container(alert_canvas)
                        .width(Length::Fill) // Take full width of the stack item
                        .height(Length::Fill) // Take full height
                        .align_x(iced::alignment::Horizontal::Right)
                        .align_y(iced::alignment::Vertical::Top);

                    Stack::new()
                        .push(padded_icon_container) // Padded icon is the base layer
                        .push(alert_indicator_container) // Dot container on top
                        .into()
                } else {
                    padded_icon_container.into() // No alert, just the padded icon
                };

                let maybe_text_element = self.data.text.as_ref().and_then(|text_content| {
                    if !text_content.is_empty() {
                        Some(tint(text(text_content.clone()), color))
                    } else {
                        None
                    }
                });

                if let Some(text_element) = maybe_text_element {
                    row![icon_with_alert, text_element].spacing(space.xs).into()
                } else {
                    icon_with_alert
                }
            }
        }
    }

    pub fn subscription(&self) -> Subscription<(String, Message)> {
        let name = self.config.name.clone();
        if let Some(listen_cmd) = self.config.listen_cmd.clone() {
            Subscription::run_with((name, listen_cmd), |data| {
                let (name, listen_cmd) = data.clone();
                channel(10, async move |mut output| {
                    let command = Command::new("bash")
                        .arg("-c")
                        .arg(&listen_cmd)
                        .stdout(Stdio::piped())
                        .spawn();

                    match command {
                        Ok(mut child) => {
                            if let Some(stdout) = child.stdout.take() {
                                let mut reader = BufReader::new(stdout).lines();
                                let mut buf = String::new();

                                // Ensure the child process is spawned in the runtime so it can
                                // make progress on its own while we await for any output.
                                tokio::spawn(async move {
                                    match child.wait().await {
                                        Ok(status) => info!("child status was: {status}"),
                                        Err(e) => warn!("child process encountered an error: {e}"),
                                    }
                                });

                                while let Some(line) = reader.next_line().await.ok().flatten() {
                                    buf.push_str(&line);
                                    buf.push('\n');
                                    match serde_json::from_str::<CustomListenData>(&buf) {
                                        Ok(event) => {
                                            buf.clear();
                                            if let Err(e) = output
                                                .try_send((name.clone(), Message::Update(event)))
                                            {
                                                error!(
                                                    "Failed to send update for custom module '{name}': {e}"
                                                );
                                            }
                                        }
                                        Err(e) if e.is_eof() => {
                                            if buf.len() > 1 << 20 {
                                                warn!(
                                                    "custom module '{name}': dropping {} bytes of unterminated JSON",
                                                    buf.len()
                                                );
                                                buf.clear();
                                            }
                                        }
                                        Err(e) => {
                                            error!(
                                                "Failed to parse JSON for custom module '{name}': {e} (payload: {buf})"
                                            );
                                            buf.clear();
                                        }
                                    }
                                }
                            } else {
                                error!("Failed to capture stdout for command: {listen_cmd}");
                            }
                        }
                        Err(error) => {
                            error!("Failed to execute command: {error}");
                        }
                    }
                })
            })
        } else {
            Subscription::none()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    fn regex(pattern: &str) -> RegexCfg {
        RegexCfg(Regex::new(pattern).expect("valid test regex"))
    }

    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::from_rgb8(r, g, b)
    }

    #[test]
    fn hex_colour_accepts_only_six_digit_hash_form() {
        assert_eq!(parse_hex_color("#ff8000"), Some(rgb(255, 128, 0)));
        assert_eq!(parse_hex_color("#FFFFFF"), Some(rgb(255, 255, 255)));
        assert_eq!(parse_hex_color("ff8000"), None);
        assert_eq!(parse_hex_color("#fff"), None);
        assert_eq!(parse_hex_color("#ff80000"), None);
        assert_eq!(parse_hex_color("#gg8000"), None);
        assert_eq!(parse_hex_color(""), None);
    }

    #[test]
    fn feed_colour_beats_matching_config_colour() {
        let colors = parse_config_colors(Some(&HashMap::from([(
            regex("critical"),
            "#000001".to_string(),
        )])));
        let resolved = resolve_color(Some("#00ff00"), &colors, "critical");
        assert_eq!(resolved, Some(rgb(0, 255, 0)));
    }

    #[test]
    fn config_colour_used_when_feed_has_none() {
        let colors = parse_config_colors(Some(&HashMap::from([(
            regex("^dnd"),
            "#112233".to_string(),
        )])));
        assert_eq!(
            resolve_color(None, &colors, "dnd-on"),
            Some(rgb(0x11, 0x22, 0x33))
        );
    }

    #[test]
    fn no_match_and_no_feed_colour_falls_back_to_theme() {
        let colors = parse_config_colors(Some(&HashMap::from([(
            regex("^dnd"),
            "#112233".to_string(),
        )])));
        assert_eq!(resolve_color(None, &colors, "notification"), None);
        assert_eq!(resolve_color(None, &[], "anything"), None);
    }

    #[test]
    fn invalid_feed_colour_falls_through_to_config() {
        let colors =
            parse_config_colors(Some(&HashMap::from([(regex("."), "#010203".to_string())])));
        assert_eq!(resolve_color(Some("red"), &colors, "x"), Some(rgb(1, 2, 3)));
        assert_eq!(resolve_color(Some("red"), &[], "x"), None);
    }

    #[test]
    fn invalid_config_colour_is_dropped_at_parse_time() {
        let colors = parse_config_colors(Some(&HashMap::from([
            (regex("bad"), "not-a-colour".to_string()),
            (regex("good"), "#abcdef".to_string()),
        ])));
        assert_eq!(colors.len(), 1);
        assert_eq!(resolve_color(None, &colors, "bad"), None);
        assert_eq!(
            resolve_color(None, &colors, "good"),
            Some(rgb(0xab, 0xcd, 0xef))
        );
    }

    #[test]
    fn old_feed_line_without_tooltip_or_color_still_parses() {
        let data: CustomListenData =
            serde_json::from_str(r#"{"text": "3", "alt": "notification"}"#).unwrap();
        assert_eq!(data.alt, "notification");
        assert_eq!(data.text.as_deref(), Some("3"));
        assert!(data.tooltip.is_none());
        assert!(data.color.is_none());
    }

    #[test]
    fn feed_line_with_tooltip_and_color_parses() {
        let data: CustomListenData = serde_json::from_str(
            r##"{"text": "3", "alt": "critical", "tooltip": "Line one\nLine two", "color": "#ff0000"}"##,
        )
        .unwrap();
        assert_eq!(data.tooltip.as_deref(), Some("Line one\nLine two"));
        assert_eq!(data.color.as_deref(), Some("#ff0000"));
    }

    #[test]
    fn feed_line_tooltip_without_text_parses() {
        let data: CustomListenData =
            serde_json::from_str(r#"{"alt": "", "tooltip": "hello"}"#).unwrap();
        assert!(data.text.is_none());
        assert_eq!(data.tooltip.as_deref(), Some("hello"));
    }

    #[test]
    fn update_drops_invalid_feed_colour() {
        let mut module =
            Custom::new(toml::from_str(r#"name = "probe""#).expect("minimal module config"));
        module.update(Message::Update(CustomListenData {
            alt: "x".into(),
            color: Some("nope".into()),
            ..Default::default()
        }));
        assert!(module.data().color.is_none());
    }
}
