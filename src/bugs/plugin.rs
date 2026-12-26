//! The core plugin as `PluginLoader` reads it: its texts and the detectors, ported or not.

use std::sync::OnceLock;

use roxmltree::{Document, Node};

pub struct DetectorInfo {
    /// Dotted.
    pub class: &'static str,
    /// The class name without the package.
    pub name: &'static str,
    pub is_enabled: bool,
    /// Types of the bugs it is said to report.
    pub reports: Vec<&'static str>,
}

/// A program that `fb` can start.
pub struct MainCommand {
    pub name: &'static str,
    pub kind: &'static str,
    pub description: String,
}

pub struct Plugin {
    pub id: &'static str,
    pub provider: &'static str,
    pub website: &'static str,
    pub description: String,
    /// In the order of the descriptor.
    pub detectors: Vec<DetectorInfo>,
    pub commands: Vec<MainCommand>,
}

impl Plugin {
    pub fn core() -> &'static Self {
        static CORE: OnceLock<Plugin> = OnceLock::new();
        CORE.get_or_init(Self::load)
    }

    /// By short name only, as `DetectorFactoryCollection.getFactory`.
    pub fn detector(&self, name: &str) -> Option<&DetectorInfo> {
        self.detectors.iter().find(|detector| detector.name == name)
    }

    pub fn detector_of_class(&self, class: &str) -> Option<&DetectorInfo> {
        self.detectors.iter().find(|detector| detector.class == class)
    }

    fn load() -> Self {
        let descriptor = parse(include_str!("../../resources/findbugs.xml"));
        let messages = parse(include_str!("../../resources/messages.xml"));
        let root = descriptor.root_element();
        let elements = |tag| root.children().filter(move |node| node.has_tag_name(tag));
        let commands = elements("FindBugsMain").map(|node| {
            let name = static_attribute(node, "cmd");
            MainCommand {
                name,
                kind: static_attribute(node, "kind"),
                description: command_description(&messages, name),
            }
        });
        let plugin = messages.root_element().children().find(|node| node.has_tag_name("Plugin"));
        Self {
            id: static_attribute(root, "pluginid"),
            provider: static_attribute(root, "provider"),
            website: static_attribute(root, "website"),
            description: plugin.map(|node| child_text(node, "ShortDescription")).unwrap_or_default(),
            detectors: elements("Detector").map(parse_detector).collect(),
            commands: commands.collect(),
        }
    }
}

fn parse_detector(node: Node<'static, 'static>) -> DetectorInfo {
    let class = static_attribute(node, "class");
    let reports = static_attribute(node, "reports");
    DetectorInfo {
        class,
        name: class.rsplit('.').next().unwrap_or(class),
        is_enabled: node.attribute("disabled") != Some("true"),
        reports: reports.split(',').filter(|kind| !kind.is_empty()).collect(),
    }
}

fn command_description(messages: &Document, name: &str) -> String {
    let commands = messages.root_element().children();
    let node = commands
        .filter(|node| node.has_tag_name("FindBugsMain"))
        .find(|node| node.attribute("cmd") == Some(name));
    node.map(|node| child_text(node, "Description").trim().to_owned()).unwrap_or_default()
}

fn child_text(node: Node, tag: &str) -> String {
    let child = node.children().find(|child| child.has_tag_name(tag));
    child.and_then(|child| child.text()).unwrap_or_default().to_owned()
}

/// Documents live as long as the program: the resources are read once.
fn parse(xml: &'static str) -> &'static Document<'static> {
    Box::leak(Box::new(Document::parse(xml).expect("bundled resource is valid XML")))
}

fn static_attribute(node: Node<'static, 'static>, name: &str) -> &'static str {
    node.attribute(name).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::Plugin;

    #[test]
    fn reads_the_core_plugin() {
        let plugin = Plugin::core();
        let math = plugin.detector("FindFloatMath").unwrap();
        assert!(!math.is_enabled);
        assert_eq!(math.reports, ["FL_MATH_USING_FLOAT_PRECISION"]);
        assert_eq!(plugin.description, "Core SpotBugs plugin");
        assert_eq!(plugin.commands[0].name, "addMessages");
    }
}
