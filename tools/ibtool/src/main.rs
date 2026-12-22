//! ibtool: compile CocoaTouch storyboards and XIBs into NIBArchive.
//!
//! This is a clean-room implementation of the documented NIBArchive
//! container (magic "NIBArchive": object/key/value/class tables with
//! varint counts and references) and a practical subset of Interface
//! Builder's XML model: view controllers, views, labels, image views,
//! buttons, colors, fonts, frames, autoresizing masks, storyboard
//! metadata and storyboard linking.
//!
//! Usage:
//!   ibtool --compilation-directory <dir> <storyboard>...
//!   ibtool --compile <out.storyboardc|out.nib> <input>
//!   ibtool --link <dir> <storyboardc>...
//!   ibtool --version

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::process::exit;

use roxmltree::{Document, Node};

// ---------------------------------------------------------------------------
// NIBArchive model + writer
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum V {
    Int(i64),
    Double(f64),
    Bool(bool),
    Nil,
    Data(Vec<u8>),
    Ref(usize),
}

struct Obj {
    class: String,
    fields: Vec<(String, V)>,
}

struct Nib {
    objs: Vec<Obj>,
}

impl Nib {
    fn new() -> Self {
        // Root object is always index 0.
        Self {
            objs: vec![Obj {
                class: "NSObject".to_string(),
                fields: Vec::new(),
            }],
        }
    }

    fn set_root(&mut self, fields: Vec<(&str, V)>) {
        self.objs[0].fields = fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
    }

    fn add(&mut self, class: &str, fields: Vec<(&str, V)>) -> usize {
        let idx = self.objs.len();
        self.objs.push(Obj {
            class: class.to_string(),
            fields: fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        });
        idx
    }

    fn string(&mut self, s: &str) -> usize {
        self.add("NSString", vec![("NS.bytes", V::Data(s.as_bytes().to_vec()))])
    }

    fn array(&mut self, items: &[usize]) -> usize {
        let mut fields: Vec<(&str, V)> = vec![("NSInlinedValue", V::Bool(true))];
        for &item in items {
            fields.push(("UINibEncoderEmptyKey", V::Ref(item)));
        }
        self.add("NSArray", fields)
    }

    fn empty_array(&mut self) -> usize {
        self.array(&[])
    }

    fn proxy(&mut self, identifier: &str) -> usize {
        let s = self.string(identifier);
        self.add(
            "UIProxyObject",
            vec![("UIProxiedObjectIdentifier", V::Ref(s))],
        )
    }

    fn color(&mut self, c: Color) -> usize {
        let rgb = self.string(&format!("{:.3} {:.3} {:.3}", c.r, c.g, c.b));
        self.add(
            "UIColor",
            vec![
                ("NSColorSpace", V::Int(2)),
                ("NSRGB", V::Ref(rgb)),
                ("UIColorComponentCount", V::Int(4)),
                ("UIRed", V::Double(c.r as f64)),
                ("UIGreen", V::Double(c.g as f64)),
                ("UIBlue", V::Double(c.b as f64)),
                ("UIAlpha", V::Double(c.a as f64)),
            ],
        )
    }

    fn font(&mut self, f: Font) -> usize {
        let name = self.string(&f.name);
        let family = self.string(&f.family);
        self.add(
            "UIFont",
            vec![
                ("UIFontName", V::Ref(name)),
                ("UIFontFamilyName", V::Ref(family)),
                ("UIFontPointSize", V::Double(f.size as f64)),
                ("UISystemFont", V::Bool(f.system)),
            ],
        )
    }

    fn image_placeholder(&mut self, name: &str) -> usize {
        let s = self.string(name);
        self.add(
            "UIImageNibPlaceholder",
            vec![
                ("UIResourceName", V::Ref(s)),
                ("UISystemSymbolResourceName", V::Nil),
            ],
        )
    }

    fn encode(&self) -> Vec<u8> {
        fn vint(mut v: u64) -> Vec<u8> {
            let mut out = Vec::new();
            loop {
                let b = (v & 0x7f) as u8;
                v >>= 7;
                if v != 0 {
                    out.push(b);
                } else {
                    out.push(b | 0x80);
                    return out;
                }
            }
        }

        // Intern keys and class names in first-appearance order.
        let mut keys: Vec<String> = Vec::new();
        let mut key_idx: HashMap<String, u32> = HashMap::new();
        let mut classes: Vec<String> = Vec::new();
        let mut class_idx: HashMap<String, u32> = HashMap::new();
        for obj in &self.objs {
            if !class_idx.contains_key(&obj.class) {
                class_idx.insert(obj.class.clone(), classes.len() as u32);
                classes.push(obj.class.clone());
            }
            for (k, _) in &obj.fields {
                if !key_idx.contains_key(k) {
                    key_idx.insert(k.clone(), keys.len() as u32);
                    keys.push(k.clone());
                }
            }
        }

        let mut objects = Vec::new();
        let mut values = Vec::new();
        let mut value_count = 0u32;
        for obj in &self.objs {
            let start = value_count;
            for (k, v) in &obj.fields {
                value_count += 1;
                let kid = key_idx[k];
                values.extend_from_slice(&vint(kid as u64));
                match v {
                    V::Int(i) => {
                        if *i >= i32::MIN as i64 && *i <= i32::MAX as i64 {
                            values.push(2);
                            values.extend_from_slice(&(*i as i32).to_le_bytes());
                        } else {
                            values.push(3);
                            values.extend_from_slice(&i.to_le_bytes());
                        }
                    }
                    V::Double(d) => {
                        values.push(7);
                        values.extend_from_slice(&d.to_le_bytes());
                    }
                    V::Bool(true) => values.push(4),
                    V::Bool(false) => values.push(5),
                    V::Nil => values.push(9),
                    V::Data(d) => {
                        values.push(8);
                        values.extend_from_slice(&vint(d.len() as u64));
                        values.extend_from_slice(d);
                    }
                    V::Ref(r) => {
                        values.push(10);
                        values.extend_from_slice(&(*r as u32).to_le_bytes());
                    }
                }
            }
            let count = value_count - start;
            objects.extend_from_slice(&vint(class_idx[&obj.class] as u64));
            objects.extend_from_slice(&vint(start as u64));
            objects.extend_from_slice(&vint(count as u64));
        }

        let mut key_table = Vec::new();
        for k in &keys {
            key_table.extend_from_slice(&vint(k.len() as u64));
            key_table.extend_from_slice(k.as_bytes());
        }

        let mut class_table = Vec::new();
        for c in &classes {
            let mut name = c.as_bytes().to_vec();
            name.push(0);
            class_table.extend_from_slice(&vint(name.len() as u64));
            class_table.extend_from_slice(&vint(0)); // no fallback classes
            class_table.extend_from_slice(&name);
        }

        let mut out = Vec::new();
        out.extend_from_slice(b"NIBArchive");
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&9u32.to_le_bytes());

        let obj_off = 50u32;
        let key_off = obj_off + objects.len() as u32;
        let val_off = key_off + key_table.len() as u32;
        let cls_off = val_off + values.len() as u32;

        out.extend_from_slice(&(self.objs.len() as u32).to_le_bytes());
        out.extend_from_slice(&obj_off.to_le_bytes());
        out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
        out.extend_from_slice(&key_off.to_le_bytes());
        out.extend_from_slice(&value_count.to_le_bytes());
        out.extend_from_slice(&val_off.to_le_bytes());
        out.extend_from_slice(&(classes.len() as u32).to_le_bytes());
        out.extend_from_slice(&cls_off.to_le_bytes());

        out.extend_from_slice(&objects);
        out.extend_from_slice(&key_table);
        out.extend_from_slice(&values);
        out.extend_from_slice(&class_table);
        out.extend_from_slice(b"LNE\0");
        out
    }
}

// ---------------------------------------------------------------------------
// Interface Builder XML model
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Color {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Color {
    fn white() -> Self {
        Self {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        }
    }
    fn black() -> Self {
        Self {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        }
    }
}

#[derive(Clone)]
struct Font {
    name: String,
    family: String,
    size: f32,
    system: bool,
}

impl Font {
    fn system_size(size: f32) -> Self {
        Self {
            name: ".SFUIText".to_string(),
            family: String::new(),
            size,
            system: true,
        }
    }
}

fn attr<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attribute(name)
}

fn attr_f32(node: Node, name: &str, default: f32) -> f32 {
    node.attribute(name)
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(default)
}

fn data_point(x: f32, y: f32) -> V {
    let mut b = Vec::with_capacity(9);
    b.push(6);
    b.extend_from_slice(&x.to_le_bytes());
    b.extend_from_slice(&y.to_le_bytes());
    V::Data(b)
}

fn data_rect(x: f32, y: f32, w: f32, h: f32) -> V {
    let mut b = Vec::with_capacity(17);
    b.push(6);
    b.extend_from_slice(&x.to_le_bytes());
    b.extend_from_slice(&y.to_le_bytes());
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    V::Data(b)
}

fn find_child<'a, 'input>(node: Node<'a, 'input>, tag: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == tag)
}

fn find_child_by_key<'a, 'input>(
    node: Node<'a, 'input>,
    tag: Option<&str>,
    key: &str,
) -> Option<Node<'a, 'input>> {
    node.children().find(|c| {
        c.is_element()
            && c.attribute("key") == Some(key)
            && tag.map(|t| c.tag_name().name() == t).unwrap_or(true)
    })
}

fn parse_color_node(node: Node, resources: &HashMap<String, Color>) -> Option<Color> {
    // A <color> or <systemColor> wrapper.
    let el = if node.tag_name().name() == "color" {
        node
    } else {
        find_child(node, "color")?
    };
    let alpha = attr_f32(el, "alpha", 1.0);
    if let Some(sys) = attr(el, "systemColor").or_else(|| attr(el, "cocoaTouchSystemColor")) {
        if let Some(c) = resources.get(sys) {
            let mut c = *c;
            c.a = alpha;
            return Some(c);
        }
        return Some(match sys {
            "blackColor" | "darkTextColor" | "labelColor" => Color::black(),
            _ => Color::white(),
        });
    }
    if let Some(w) = attr(el, "white") {
        let w = w.parse::<f32>().unwrap_or(1.0);
        return Some(Color {
            r: w,
            g: w,
            b: w,
            a: alpha,
        });
    }
    let r = attr_f32(el, "red", 1.0);
    let g = attr_f32(el, "green", 1.0);
    let b = attr_f32(el, "blue", 1.0);
    Some(Color { r, g, b, a: alpha })
}

fn parse_color_field(
    node: Node,
    key: &str,
    resources: &HashMap<String, Color>,
) -> Option<Color> {
    let child = find_child_by_key(node, None, key)?;
    parse_color_node(child, resources)
}

fn parse_font(node: Node) -> Font {
    let fd = find_child_by_key(node, Some("fontDescription"), "fontDescription")
        .or_else(|| find_child(node, "fontDescription"));
    let Some(fd) = fd else {
        return Font::system_size(17.0);
    };
    let ty = attr(fd, "type").unwrap_or("system");
    let size = attr_f32(fd, "pointSize", 17.0);
    let (name, family, system): (String, String, bool) = match ty {
        "system" => (".SFUIText".into(), String::new(), true),
        "boldSystem" => (".SFUIText-Bold".into(), String::new(), true),
        "semiboldSystem" => (".SFUIText-Semibold".into(), String::new(), true),
        "mediumSystem" => (".SFUIText-Medium".into(), String::new(), true),
        "lightSystem" => (".SFUIText-Light".into(), String::new(), true),
        "italicSystem" => (".SFUIText-Italic".into(), String::new(), true),
        "custom" => {
            let family = attr(fd, "family").or_else(|| attr(fd, "name")).unwrap_or("Helvetica");
            let name = attr(fd, "name")
                .map(|n| n.to_string())
                .unwrap_or_else(|| family.to_string());
            (name, family.to_string(), false)
        }
        _ => (".SFUIText".into(), String::new(), true),
    };
    Font {
        name,
        family,
        size,
        system,
    }
}

fn content_mode_index(s: &str) -> i32 {
    match s {
        "scaleToFill" => 0,
        "scaleAspectFit" => 1,
        "scaleAspectFill" => 2,
        "redraw" => 3,
        "center" => 4,
        "top" => 5,
        "bottom" => 6,
        "left" => 7,
        "right" => 8,
        "topLeft" => 9,
        "topRight" => 10,
        "bottomLeft" => 11,
        "bottomRight" => 12,
        _ => 0,
    }
}

fn autoresizing_mask(node: Node, default: i32) -> i32 {
    let Some(mask) = find_child_by_key(node, Some("autoresizingMask"), "autoresizingMask") else {
        return default;
    };
    let mut value = 0;
    let yes = |name: &str| attr(mask, name) == Some("YES");
    if yes("flexibleMinX") {
        value |= 1;
    }
    if yes("widthSizable") {
        value |= 2;
    }
    if yes("flexibleMaxX") {
        value |= 4;
    }
    if yes("flexibleMinY") {
        value |= 8;
    }
    if yes("heightSizable") {
        value |= 16;
    }
    if yes("flexibleMaxY") {
        value |= 32;
    }
    value
}

fn text_alignment(node: Node) -> i32 {
    match attr(node, "textAlignment").unwrap_or("natural") {
        "left" => 0,
        "center" => 1,
        "right" => 2,
        "justified" => 3,
        _ => 4,
    }
}

fn view_class_for_tag(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "view" => "UIView",
        "imageView" => "UIImageView",
        "label" => "UILabel",
        "button" => "UIButton",
        "switch" => "UISwitch",
        "textField" => "UITextField",
        "textView" => "UITextView",
        "scrollView" => "UIScrollView",
        "tableView" => "UITableView",
        "tableViewCell" => "UITableViewCell",
        "collectionView" => "UICollectionView",
        "collectionViewCell" => "UICollectionViewCell",
        "stackView" => "UIStackView",
        "activityIndicatorView" => "UIActivityIndicatorView",
        "progressView" => "UIProgressView",
        "slider" => "UISlider",
        "stepper" => "UIStepper",
        "segmentedControl" => "UISegmentedControl",
        "searchBar" => "UISearchBar",
        "navigationBar" => "UINavigationBar",
        "toolbar" => "UIToolbar",
        "tabBar" => "UITabBar",
        "visualEffectView" => "UIVisualEffectView",
        "mapView" => "MKMapView",
        "webView" => "WKWebView",
        "glkView" => "GLKView",
        "sceneKitView" => "SCNView",
        "skView" => "SKView",
        "mtkView" => "MTKView",
        "datePicker" => "UIDatePicker",
        "pickerView" => "UIPickerView",
        "containerView" => "UIView",
        _ => return None,
    })
}

fn controller_class_for_tag(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "viewController" => "UIViewController",
        "navigationController" => "UINavigationController",
        "tableViewController" => "UITableViewController",
        "collectionViewController" => "UICollectionViewController",
        "tabBarController" => "UITabBarController",
        "splitViewController" => "UISplitViewController",
        "pageViewController" => "UIPageViewController",
        "avPlayerViewController" => "AVPlayerViewController",
        "glkViewController" => "GLKViewController",
        _ => return None,
    })
}

fn custom_class_name(node: Node, cli_module: Option<&str>) -> Option<String> {
    let cls = attr(node, "customClass")?;
    let module = attr(node, "customModule").or_else(|| {
        if attr(node, "customModuleProvider") == Some("target") {
            cli_module
        } else {
            None
        }
    });
    Some(match module {
        Some(m) if !m.is_empty() => format!("{}.{}", m, cls),
        _ => cls.to_string(),
    })
}

fn parse_view(
    node: Node,
    nib: &mut Nib,
    resources: &HashMap<String, Color>,
    cli_module: Option<&str>,
    is_root: bool,
    warnings: &mut Vec<String>,
    all_views: &mut Vec<usize>,
) -> usize {
    let tag = node.tag_name().name();
    let base_class = view_class_for_tag(tag).unwrap_or_else(|| {
        warnings.push(format!(
            "unsupported view element <{}> compiled as plain UIView",
            tag
        ));
        "UIView"
    });

    // Build subviews first (bottom-up so object indices are already known).
    let mut subview_nodes: Vec<Node> = Vec::new();
    if let Some(subs) = find_child(node, "subviews") {
        for child in subs.children().filter(|c| c.is_element()) {
            if view_class_for_tag(child.tag_name().name()).is_some()
                || child.tag_name().name() == "view"
            {
                subview_nodes.push(child);
            }
        }
    }
    let mut subview_refs = Vec::new();
    for child in subview_nodes {
        let child_ref = parse_view(
            child,
            nib,
            resources,
            cli_module,
            false,
            warnings,
            all_views,
        );
        subview_refs.push(child_ref);
    }

    let mut fields: Vec<(&str, V)> = Vec::new();

    // Frame -> bounds + center.
    if let Some(rect) = find_child_by_key(node, Some("rect"), "frame") {
        let x = attr_f32(rect, "x", 0.0);
        let y = attr_f32(rect, "y", 0.0);
        let w = attr_f32(rect, "width", 0.0);
        let h = attr_f32(rect, "height", 0.0);
        fields.push(("UIBounds", data_rect(0.0, 0.0, w, h)));
        fields.push(("UICenter", data_point(x + w / 2.0, y + h / 2.0)));
    }

    if let Some(cm) = attr(node, "contentMode") {
        let idx = content_mode_index(cm);
        if idx != 0 {
            fields.push(("UIContentMode", V::Int(idx as i64)));
        }
    }
    if let Some(bg) = parse_color_field(node, "backgroundColor", resources) {
        let c = nib.color(bg);
        fields.push(("UIBackgroundColor", V::Ref(c)));
    }
    fields.push(("UIAutoresizingMask", V::Int(autoresizing_mask(node, if is_root { 18 } else { 36 }) as i64)));
    fields.push(("UIAutoresizeSubviews", V::Bool(true)));
    if attr(node, "translatesAutoresizingMaskIntoConstraints") == Some("NO") {
        fields.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", V::Bool(true)));
    }
    if attr(node, "userInteractionEnabled") == Some("NO") {
        fields.push(("UIUserInteractionDisabled", V::Bool(true)));
    }
    if attr(node, "opaque") == Some("YES") {
        fields.push(("UIOpaque", V::Bool(true)));
    }
    if attr(node, "clipsSubviews") == Some("YES") {
        fields.push(("UIClipsToBounds", V::Bool(true)));
    }
    if let (Some(h), Some(v)) = (
        attr(node, "horizontalHuggingPriority"),
        attr(node, "verticalHuggingPriority"),
    ) {
        let s = nib.string(&format!("{{{}, {}}}", h, v));
        fields.push(("UIViewContentHuggingPriority", V::Ref(s)));
    }

    if base_class == "UILabel" {
        if let Some(text) = attr(node, "text") {
            let s = nib.string(text);
            fields.push(("UIText", V::Ref(s)));
        }
        let f = parse_font(node);
        let font = nib.font(f);
        fields.push(("UIFont", V::Ref(font)));
        let color = parse_color_field(node, "textColor", resources).unwrap_or_else(Color::black);
        let c = nib.color(color);
        fields.push(("UITextColor", V::Ref(c)));
        fields.push(("UITextAlignment", V::Int(text_alignment(node) as i64)));
        fields.push(("UIShadowOffset", data_point(0.0, -1.0)));
        if attr(node, "adjustsFontSizeToFit") == Some("YES") {
            fields.push(("UIAdjustsFontSizeToFit", V::Bool(true)));
        }
        if let Some(min) = attr(node, "minimumFontSize") {
            if let Ok(v) = min.parse::<f64>() {
                fields.push(("UIMinimumFontSize", V::Double(v)));
            }
        }
        if let Some(mode) = attr(node, "lineBreakMode") {
            let m = match mode {
                "wordWrapping" => 0,
                "charWrapping" => 1,
                "clipping" => 2,
                "truncatingHead" => 3,
                "truncatingTail" => 4,
                "truncatingMiddle" => 5,
                _ => 4,
            };
            fields.push(("UILineBreakMode", V::Int(m)));
        }
    } else if base_class == "UIImageView" {
        if let Some(image) = attr(node, "image") {
            let img = nib.image_placeholder(image);
            fields.push(("UIImage", V::Ref(img)));
        }
    } else if base_class == "UIButton" {
        if let Some(title) = attr(node, "title") {
            let s = nib.string(title);
            fields.push(("UINormalStateTitle", V::Ref(s)));
        }
    }

    if !subview_refs.is_empty() {
        let arr = nib.array(&subview_refs);
        fields.push(("UISubviews", V::Ref(arr)));
    }

    let custom = custom_class_name(node, cli_module);
    let obj = if let Some(custom) = custom {
        // Wrap custom-class views in UIClassSwapper so UIKit instantiates
        // the app's subclass while keeping the base class's encoded values.
        let orig = nib.string(base_class);
        let name = nib.string(&custom);
        let mut wrapped: Vec<(&str, V)> = vec![
            ("UIOriginalClassName", V::Ref(orig)),
            ("UIClassName", V::Ref(name)),
        ];
        wrapped.extend(fields);
        nib.add("UIClassSwapper", wrapped)
    } else {
        nib.add(base_class, fields)
    };
    all_views.push(obj);
    obj
}

fn collect_resources(doc: &Document, resources: &mut HashMap<String, Color>) {
    for node in doc.descendants() {
        if node.is_element() && node.tag_name().name() == "systemColor" {
            if let Some(name) = node.attribute("name") {
                if let Some(c) = find_child(node, "color") {
                    let alpha = attr_f32(c, "alpha", 1.0);
                    let color = if let Some(w) = c.attribute("white") {
                        let w = w.parse::<f32>().unwrap_or(1.0);
                        Color {
                            r: w,
                            g: w,
                            b: w,
                            a: alpha,
                        }
                    } else {
                        Color {
                            r: attr_f32(c, "red", 1.0),
                            g: attr_f32(c, "green", 1.0),
                            b: attr_f32(c, "blue", 1.0),
                            a: alpha,
                        }
                    };
                    resources.insert(name.to_string(), color);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Storyboard compiler
// ---------------------------------------------------------------------------

fn vc_class_for_tag(tag: &str) -> &'static str {
    controller_class_for_tag(tag).unwrap_or("UIViewController")
}

fn compile_storyboard(
    input: &Path,
    out: &Path,
    cli_module: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let text = fs::read_to_string(input)
        .map_err(|e| format!("read {}: {}", input.display(), e))?;
    let doc = Document::parse(&text).map_err(|e| format!("parse {}: {}", input.display(), e))?;
    let root = doc.root_element();
    if root.tag_name().name() != "document" {
        return Err(format!("{}: not an Interface Builder document", input.display()));
    }
    let mut resources = HashMap::new();
    collect_resources(&doc, &mut resources);

    let scenes = root
        .children()
        .find(|c| c.is_element() && c.tag_name().name() == "scenes")
        .ok_or_else(|| format!("{}: no <scenes>", input.display()))?;

    if out.exists() {
        let _ = fs::remove_dir_all(out);
    }
    fs::create_dir_all(out).map_err(|e| format!("mkdir {}: {}", out.display(), e))?;

    let mut id_to_nib: HashMap<String, String> = HashMap::new();
    let mut identifier_map: Vec<(String, String)> = Vec::new();

    for scene in scenes.children().filter(|c| c.is_element() && c.tag_name().name() == "scene") {
        let objects = find_child(scene, "objects")
            .ok_or_else(|| format!("{}: scene without <objects>", input.display()))?;
        let mut vc_node = None;
        for child in objects.children().filter(|c| c.is_element()) {
            let tag = child.tag_name().name();
            if child.attribute("sceneMemberID") == Some("viewController")
                || controller_class_for_tag(tag).is_some()
            {
                vc_node = Some(child);
                break;
            }
        }
        let vc_node = vc_node.ok_or_else(|| {
            format!("{}: scene without a view controller", input.display())
        })?;
        let vc_id = attr(vc_node, "id")
            .ok_or_else(|| format!("{}: view controller without id", input.display()))?
            .to_string();
        let vc_nib_name = attr(vc_node, "storyboardIdentifier")
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("UIViewController-{}", vc_id));
        id_to_nib.insert(vc_id.clone(), vc_nib_name.clone());
        if !identifier_map.iter().any(|(k, _)| k == &vc_nib_name) {
            identifier_map.push((vc_nib_name.clone(), vc_nib_name.clone()));
        }

        // Scene nib: view controller top-level object + storyboard wiring.
        let mut scene_nib = Nib::new();
        let base = vc_class_for_tag(vc_node.tag_name().name());
        let custom_name = custom_class_name(vc_node, cli_module);
        let mut vc_fields: Vec<(&str, V)> = Vec::new();
        if let Some(id) = attr(vc_node, "storyboardIdentifier") {
            let s = scene_nib.string(id);
            vc_fields.push(("UIStoryboardIdentifier", V::Ref(s)));
        }

        // View hierarchy, if any (kept in a separate view nib).
        let view_node = vc_node
            .children()
            .find(|c| c.is_element() && c.attribute("key") == Some("view"));
        let mut vc_obj_class = base.to_string();
        if view_node.is_some() {
            let view_node = view_node.unwrap();
            let view_id = attr(view_node, "id").ok_or_else(|| {
                format!("{}: view without id in scene {}", input.display(), vc_id)
            })?;
            let view_nib_name = format!("{}-view-{}", vc_id, view_id);

            let mut view_nib = Nib::new();
            let mut view_objects = Vec::new();
            let view_ref = parse_view(
                view_node,
                &mut view_nib,
                &resources,
                cli_module,
                true,
                warnings,
                &mut view_objects,
            );
            let fowner = view_nib.proxy("IBFilesOwner");
            let view_label = view_nib.string("view");
            let view_conn = view_nib.add(
                "UIRuntimeOutletConnection",
                vec![
                    ("UILabel", V::Ref(view_label)),
                    ("UISource", V::Ref(fowner)),
                    ("UIDestination", V::Ref(view_ref)),
                ],
            );
            let top = view_nib.array(&[view_ref]);
            let objects_arr = view_nib.array(&view_objects);
            let conns = view_nib.array(&[view_conn]);
            let windows = view_nib.empty_array();
            let access = view_nib.empty_array();
            let kv = view_nib.empty_array();
            let traits = view_nib.empty_array();
            view_nib.set_root(vec![
                ("UINibTopLevelObjectsKey", V::Ref(top)),
                ("UINibObjectsKey", V::Ref(objects_arr)),
                ("UINibConnectionsKey", V::Ref(conns)),
                ("UINibVisibleWindowsKey", V::Ref(windows)),
                ("UINibAccessibilityConfigurationsKey", V::Ref(access)),
                ("UINibTraitStorageListsKey", V::Ref(traits)),
                ("UINibKeyValuePairsKey", V::Ref(kv)),
            ]);
            let view_nib_path = out.join(format!("{}.nib", view_nib_name));
            fs::write(&view_nib_path, view_nib.encode())
                .map_err(|e| format!("write {}: {}", view_nib_path.display(), e))?;

            let sname = scene_nib.string(&view_nib_name);
            vc_fields.push(("UINibName", V::Ref(sname)));
        }

        if custom_name.is_some() {
            vc_obj_class = "UIClassSwapper".to_string();
        }
        // Create the VC object after its fields (strings/colors) so refs are
        // valid; UIClassSwapper carries original class + custom class name.
        let vc_obj = if vc_obj_class == "UIClassSwapper" {
            let orig = scene_nib.string(base);
            let name = scene_nib.string(custom_name.as_deref().unwrap_or(""));
            let mut fields: Vec<(&str, V)> = vec![
                ("UIOriginalClassName", V::Ref(orig)),
                ("UIClassName", V::Ref(name)),
            ];
            fields.extend(vc_fields);
            scene_nib.add("UIClassSwapper", fields)
        } else {
            scene_nib.add(base, vc_fields)
        };

        let fowner = scene_nib.proxy("IBFilesOwner");
        let sb_placeholder = scene_nib.proxy("UIStoryboardPlaceholder");
        let files_label = scene_nib.string("sceneViewController");
        let sb_label = scene_nib.string("storyboard");
        let files_conn = scene_nib.add(
            "UIRuntimeOutletConnection",
            vec![
                ("UILabel", V::Ref(files_label)),
                ("UISource", V::Ref(fowner)),
                ("UIDestination", V::Ref(vc_obj)),
            ],
        );
        let sb_conn = scene_nib.add(
            "UIRuntimeOutletConnection",
            vec![
                ("UILabel", V::Ref(sb_label)),
                ("UISource", V::Ref(vc_obj)),
                ("UIDestination", V::Ref(sb_placeholder)),
            ],
        );
        let top = scene_nib.array(&[vc_obj, fowner, sb_placeholder]);
        let objects_arr = scene_nib.array(&[vc_obj, fowner, sb_placeholder]);
        let conns = scene_nib.array(&[files_conn, sb_conn]);
        let windows = scene_nib.empty_array();
        let access = scene_nib.empty_array();
        let kv = scene_nib.empty_array();
        let traits = scene_nib.empty_array();
        scene_nib.set_root(vec![
            ("UINibTopLevelObjectsKey", V::Ref(top)),
            ("UINibObjectsKey", V::Ref(objects_arr)),
            ("UINibConnectionsKey", V::Ref(conns)),
            ("UINibVisibleWindowsKey", V::Ref(windows)),
            ("UINibAccessibilityConfigurationsKey", V::Ref(access)),
            ("UINibTraitStorageListsKey", V::Ref(traits)),
            ("UINibKeyValuePairsKey", V::Ref(kv)),
        ]);
        let scene_nib_path = out.join(format!("{}.nib", vc_nib_name));
        fs::write(&scene_nib_path, scene_nib.encode())
            .map_err(|e| format!("write {}: {}", scene_nib_path.display(), e))?;

        // Segues are not in the pinned templates; report them rather than
        // silently dropping navigation if a document contains them.
        for desc in vc_node.descendants() {
            if desc.is_element() && desc.tag_name().name() == "segue" {
                warnings.push(format!(
                    "{}: segue '{}' is not compiled yet",
                    input.display(),
                    attr(desc, "identifier")
                        .or_else(|| attr(desc, "kind"))
                        .unwrap_or("?")
                ));
            }
        }
    }

    // Storyboard metadata plist.
    let mut id_dict = plist::Dictionary::new();
    for (k, v) in &identifier_map {
        id_dict.insert(k.clone(), plist::Value::String(v.clone()));
    }
    let mut info = plist::Dictionary::new();
    info.insert("UIStoryboardVersion".to_string(), plist::Value::Integer(1.into()));
    info.insert(
        "UIViewControllerIdentifiersToNibNames".to_string(),
        plist::Value::Dictionary(id_dict),
    );
    if let Some(init) = root.attribute("initialViewController") {
        let target = id_to_nib.get(init).cloned().unwrap_or_else(|| init.to_string());
        info.insert(
            "UIStoryboardDesignatedEntryPointIdentifier".to_string(),
            plist::Value::String(target),
        );
    }
    let info_path = out.join("Info.plist");
    let mut file = fs::File::create(&info_path)
        .map_err(|e| format!("create {}: {}", info_path.display(), e))?;
    plist::Value::Dictionary(info)
        .to_writer_binary(&mut file)
        .map_err(|e| format!("write {}: {}", info_path.display(), e))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// XIB compiler (single-nib documents)
// ---------------------------------------------------------------------------

fn compile_xib(
    input: &Path,
    out: &Path,
    cli_module: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let text = fs::read_to_string(input)
        .map_err(|e| format!("read {}: {}", input.display(), e))?;
    let doc = Document::parse(&text).map_err(|e| format!("parse {}: {}", input.display(), e))?;
    let root = doc.root_element();
    let mut resources = HashMap::new();
    collect_resources(&doc, &mut resources);

    let objects = find_child(root, "objects")
        .ok_or_else(|| format!("{}: no <objects>", input.display()))?;
    let mut nib = Nib::new();
    let mut top_refs = Vec::new();
    let mut all_views = Vec::new();
    for child in objects.children().filter(|c| c.is_element()) {
        let tag = child.tag_name().name();
        if view_class_for_tag(tag).is_some() {
            let r = parse_view(
                child,
                &mut nib,
                &resources,
                cli_module,
                true,
                warnings,
                &mut all_views,
            );
            top_refs.push(r);
        } else {
            warnings.push(format!(
                "{}: unsupported XIB top-level element <{}> skipped",
                input.display(),
                tag
            ));
        }
    }
    let top = nib.array(&top_refs);
    let objects_arr = nib.array(&all_views);
    let conns = nib.empty_array();
    nib.set_root(vec![
        ("UINibTopLevelObjectsKey", V::Ref(top)),
        ("UINibObjectsKey", V::Ref(objects_arr)),
        ("UINibConnectionsKey", V::Ref(conns)),
    ]);
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {}", parent.display(), e))?;
        }
    }
    fs::write(out, nib.encode()).map_err(|e| format!("write {}: {}", out.display(), e))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

fn copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    if src == dst {
        return Ok(());
    }
    let name = src
        .file_name()
        .ok_or_else(|| format!("invalid input path: {}", src.display()))?;
    let target = dst.join(name);
    if target.exists() {
        fs::remove_dir_all(&target)
            .or_else(|_| fs::remove_file(&target))
            .map_err(|e| format!("remove {}: {}", target.display(), e))?;
    }
    fs::create_dir_all(&target).map_err(|e| format!("mkdir {}: {}", target.display(), e))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read_dir {}: {}", src.display(), e))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let sp = entry.path();
        let dp = target.join(entry.file_name());
        if sp.is_dir() {
            copy_dir(&sp, &target)?;
        } else {
            fs::copy(&sp, &dp)
                .map_err(|e| format!("copy {} -> {}: {}", sp.display(), dp.display(), e))?;
        }
    }
    Ok(())
}

fn link_storyboards(dest: &Path, inputs: &[String]) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("mkdir {}: {}", dest.display(), e))?;
    for input in inputs {
        let src = Path::new(input);
        if !src.exists() {
            return Err(format!("missing input: {}", input));
        }
        copy_dir(src, dest)?;
    }
    Ok(())
}

fn version() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>com.apple.ibtool.version</key>
	<dict>
		<key>bundle-version</key>
		<string>23000</string>
		<key>build-version</key>
		<string>23000</string>
	</dict>
</dict>
</plist>
"#;
    print!("{}", xml);
}

fn main() {
    let argv: Vec<String> = env::args().skip(1).collect();
    if argv.is_empty() || argv.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!("usage: ibtool --compilation-directory <dir> <storyboard>...");
        eprintln!("       ibtool --compile <out.storyboardc|out.nib> <input>");
        eprintln!("       ibtool --link <dir> <storyboardc>...");
        eprintln!("       ibtool --version");
        exit(0);
    }
    if argv.iter().any(|a| a == "--version" || a == "-version") {
        version();
        return;
    }

    let mut compile: Option<String> = None;
    let mut compilation_dir: Option<String> = None;
    let mut link_dir: Option<String> = None;
    let mut module: Option<String> = None;
    let mut inputs: Vec<String> = Vec::new();

    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--compile" => {
                if i + 1 >= argv.len() {
                    eprintln!("ibtool: --compile requires a path");
                    exit(1);
                }
                compile = Some(argv[i + 1].clone());
                i += 2;
            }
            "--compilation-directory" => {
                if i + 1 >= argv.len() {
                    eprintln!("ibtool: --compilation-directory requires a path");
                    exit(1);
                }
                compilation_dir = Some(argv[i + 1].clone());
                i += 2;
            }
            "--link" => {
                if i + 1 >= argv.len() {
                    eprintln!("ibtool: --link requires a path");
                    exit(1);
                }
                link_dir = Some(argv[i + 1].clone());
                i += 2;
            }
            "--module" => {
                if i + 1 < argv.len() {
                    module = Some(argv[i + 1].clone());
                    i += 2;
                } else {
                    i += 1;
                }
            }
            "--output-format" | "--minimum-deployment-target" | "--target-device"
            | "--errors" | "--warnings" | "--notices" | "--bundle-identifier"
            | "--product-name" | "--output-partial-info-plist" => {
                i += 2;
            }
            other if other.starts_with('-') => {
                i += 1;
            }
            other => {
                inputs.push(other.to_string());
                i += 1;
            }
        }
    }

    let mut warnings: Vec<String> = Vec::new();
    let result: Result<(), String> = (|| {
        if let Some(dest) = &link_dir {
            return link_storyboards(Path::new(dest), &inputs);
        }
        if let Some(out) = &compile {
            let out_path = Path::new(out);
            if inputs.is_empty() {
                return Err("--compile requires an input file".to_string());
            }
            let input = Path::new(&inputs[0]);
            let ext = input
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "storyboard" {
                return compile_storyboard(input, out_path, module.as_deref(), &mut warnings);
            }
            return compile_xib(input, out_path, module.as_deref(), &mut warnings);
        }
        if let Some(dir) = &compilation_dir {
            let dir_path = Path::new(dir);
            if inputs.is_empty() {
                return Err("--compilation-directory requires an input file".to_string());
            }
            for input in &inputs {
                let input_path = Path::new(input);
                let ext = input_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let base = input_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| format!("invalid input: {}", input))?;
                if ext == "storyboard" {
                    let out = dir_path.join(format!("{}.storyboardc", base));
                    compile_storyboard(input_path, &out, module.as_deref(), &mut warnings)?;
                } else if ext == "xib" {
                    let out = dir_path.join(format!("{}.nib", base));
                    compile_xib(input_path, &out, module.as_deref(), &mut warnings)?;
                } else {
                    return Err(format!("unsupported input: {}", input));
                }
            }
            return Ok(());
        }
        Err("nothing to do (need --compile, --compilation-directory, or --link)".to_string())
    })();

    for w in &warnings {
        eprintln!("warning: ibtool: {}", w);
    }
    if let Err(e) = result {
        eprintln!("error: ibtool: {}", e);
        exit(1);
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn read_vint(data: &[u8], pos: &mut usize) -> u64 {
        let mut result = 0u64;
        let mut shift = 0u32;
        loop {
            let b = data[*pos];
            *pos += 1;
            result |= ((b & 0x7f) as u64) << shift;
            shift += 7;
            if b & 0x80 != 0 {
                return result;
            }
        }
    }

    fn sanity_decode(data: &[u8]) {
        assert_eq!(&data[..10], b"NIBArchive");
        let u32_at = |off: usize| u32::from_le_bytes(data[off..off + 4].try_into().unwrap());
        let obj_count = u32_at(18) as usize;
        let obj_off = u32_at(22) as usize;
        let key_count = u32_at(26) as usize;
        let key_off = u32_at(30) as usize;
        let val_count = u32_at(34) as usize;
        let val_off = u32_at(38) as usize;
        let cls_count = u32_at(42) as usize;
        let cls_off = u32_at(46) as usize;
        assert!(obj_count > 0 && key_count > 0 && val_count > 0 && cls_count > 0);
        assert!(obj_off >= 50 && key_off > obj_off && val_off > key_off && cls_off > val_off);

        // Parse objects and check all references are in range.
        let mut p = obj_off;
        for _ in 0..obj_count {
            let cls = read_vint(data, &mut p) as usize;
            let start = read_vint(data, &mut p) as usize;
            let count = read_vint(data, &mut p) as usize;
            assert!(cls < cls_count);
            assert!(start + count <= val_count);
        }

        // Parse values and verify key indices and ref ranges.
        let mut p = val_off;
        for _ in 0..val_count {
            let key = read_vint(data, &mut p) as usize;
            assert!(key < key_count);
            let ty = data[p];
            p += 1;
            match ty {
                0 => p += 1,
                1 => p += 2,
                2 => p += 4,
                3 => p += 8,
                4 | 5 | 9 => {}
                6 => p += 4,
                7 => p += 8,
                8 => {
                    let n = read_vint(data, &mut p) as usize;
                    p += n;
                }
                10 => {
                    let r = u32::from_le_bytes(data[p..p + 4].try_into().unwrap()) as usize;
                    p += 4;
                    assert!(r < obj_count);
                }
                other => panic!("unexpected type {}", other),
            }
        }
        assert!(p <= data.len());
    }

    #[test]
    fn encodes_reference_graph() {
        let mut nib = Nib::new();
        let s = nib.string("Main");
        let arr = nib.array(&[s]);
        let proxy = nib.proxy("IBFilesOwner");
        let empty = nib.empty_array();
        nib.set_root(vec![
            ("UINibTopLevelObjectsKey", V::Ref(arr)),
            ("UINibObjectsKey", V::Ref(proxy)),
            ("UINibKeyValuePairsKey", V::Ref(empty)),
        ]);
        let bytes = nib.encode();
        sanity_decode(&bytes);
    }

    #[test]
    fn compiles_minimal_storyboard() {
        let dir = env::temp_dir().join(format!("ibtool-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let sb = dir.join("Main.storyboard");
        fs::write(
            &sb,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<document type="com.apple.InterfaceBuilder3.CocoaTouch.Storyboard.XIB" version="3.0" targetRuntime="iOS.CocoaTouch" initialViewController="BYZ-38-t0r">
  <scenes>
    <scene sceneID="tne-QT-ifu">
      <objects>
        <viewController id="BYZ-38-t0r" customClass="CAPBridgeViewController" customModule="Capacitor" sceneMemberID="viewController"/>
        <placeholder placeholderIdentifier="IBFirstResponder" id="dkx-z0-nzr" sceneMemberID="firstResponder"/>
      </objects>
    </scene>
  </scenes>
</document>"#,
        )
        .unwrap();
        let out = dir.join("Main.storyboardc");
        let mut warnings = Vec::new();
        compile_storyboard(&sb, &out, None, &mut warnings).unwrap();
        assert!(out.join("Info.plist").is_file());
        let nib_path = out.join("UIViewController-BYZ-38-t0r.nib");
        assert!(nib_path.is_file());
        sanity_decode(&fs::read(&nib_path).unwrap());
        let info: plist::Value = plist::Value::from_file(out.join("Info.plist")).unwrap();
        let dict = info.as_dictionary().unwrap();
        assert_eq!(dict["UIStoryboardVersion"].as_signed_integer(), Some(1));
        assert_eq!(
            dict["UIStoryboardDesignatedEntryPointIdentifier"].as_string(),
            Some("UIViewController-BYZ-38-t0r")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compiles_view_hierarchy() {
        let dir = env::temp_dir().join(format!("ibtool-view-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let sb = dir.join("LaunchScreen.storyboard");
        fs::write(
            &sb,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<document type="com.apple.InterfaceBuilder3.CocoaTouch.Storyboard.XIB" version="3.0" targetRuntime="iOS.CocoaTouch" launchScreen="YES" initialViewController="01J-lp-oVM">
  <scenes>
    <scene sceneID="EHf-IW-A2E">
      <objects>
        <viewController id="01J-lp-oVM" sceneMemberID="viewController">
          <view key="view" contentMode="scaleToFill" id="Ze5-6b-2t3">
            <rect key="frame" x="0.0" y="0.0" width="375" height="667"/>
            <autoresizingMask key="autoresizingMask" widthSizable="YES" heightSizable="YES"/>
            <subviews>
              <label opaque="NO" userInteractionEnabled="NO" contentMode="left" text="Hello" textAlignment="center" lineBreakMode="middleTruncation" id="lbl-1">
                <rect key="frame" x="0.0" y="202" width="375" height="43"/>
                <fontDescription key="fontDescription" type="boldSystem" pointSize="36"/>
              </label>
            </subviews>
            <color key="backgroundColor" white="1" alpha="1" colorSpace="custom" customColorSpace="calibratedWhite"/>
          </view>
        </viewController>
      </objects>
    </scene>
  </scenes>
</document>"#,
        )
        .unwrap();
        let out = dir.join("LaunchScreen.storyboardc");
        let mut warnings = Vec::new();
        compile_storyboard(&sb, &out, None, &mut warnings).unwrap();
        let view_nib = out.join("01J-lp-oVM-view-Ze5-6b-2t3.nib");
        assert!(view_nib.is_file());
        sanity_decode(&fs::read(&view_nib).unwrap());
        sanity_decode(&fs::read(out.join("UIViewController-01J-lp-oVM.nib")).unwrap());
        let _ = fs::remove_dir_all(&dir);
    }
}
