//! Renders a note's YAML frontmatter in the preview as a properties table:
//! one row per key, lists as chips, tags with `#`. Frontmatter it can't read
//! is left to the text view, which shows it as a YAML code block.

use gpui_kit::component::description_list::{DescriptionItem, DescriptionList};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::*;
use mdedit_markdown::{Property, PropertyValue, parse_properties};

const NODE_NAME: &str = "mdedit-properties";

#[derive(Default)]
pub struct PropertiesPlugin;

impl MarkdownPlugin for PropertiesPlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        NODE_NAME
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Yaml(yaml) = node else {
            return None;
        };
        let props = parse_properties(&yaml.value)?;
        if props.is_empty() {
            return None;
        }
        let text = props
            .iter()
            .map(|p| format!("{}: {}", p.key, plain(&p.value)))
            .collect::<Vec<_>>()
            .join("\n");
        Some(
            MarkdownNode::new(NODE_NAME, props).text(text).markdown(
                cx.node_source(node)
                    .unwrap_or(yaml.value.as_str())
                    .to_string(),
            ),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let props = node.data::<Vec<Property>>().cloned().unwrap_or_default();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let items = props.into_iter().map(|prop| {
            let is_tags = matches!(prop.key.to_lowercase().as_str(), "tags" | "tag");
            let value: AnyElement = match prop.value {
                PropertyValue::Text(text) if text.is_empty() => {
                    div().text_color(muted).child("—").into_any_element()
                }
                PropertyValue::Text(text) => div().child(text).into_any_element(),
                PropertyValue::List(items) => h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(items.into_iter().map(|item| {
                        let label = if is_tags {
                            format!("#{}", item.trim_start_matches('#'))
                        } else {
                            item
                        };
                        Tag::secondary().small().child(label)
                    }))
                    .into_any_element(),
                PropertyValue::Raw(raw) => div()
                    .font_family(theme.mono_font_family.clone())
                    .text_xs()
                    .text_color(muted)
                    .child(raw)
                    .into_any_element(),
            };
            DescriptionItem::new(prop.key).value(value)
        });
        div().mb_4().child(
            DescriptionList::horizontal()
                .bordered(true)
                .columns(1)
                .label_width(rems(8.))
                .children(items),
        )
    }
}

fn plain(value: &PropertyValue) -> String {
    match value {
        PropertyValue::Text(t) | PropertyValue::Raw(t) => t.clone(),
        PropertyValue::List(items) => items.join(", "),
    }
}
