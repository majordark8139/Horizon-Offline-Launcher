//! Tag text output: `StringTagVisitor` (compact SNBT) and
//! `TextComponentTagVisitor` (the coloured form commands print), plus Java's
//! number formatting.
use crate::text::{self, Style, Text};
use horizon_world::nbt::Tag;
use horizon_world::snbt_text::string_of;
pub use horizon_world::snbt_text::{java_double, java_float, quote_and_escape, to_snbt};

// ---- the coloured form -----------------------------------------------------

/// Writer provenance for a live moving-piston command read, or its selected subtree.
#[derive(Clone, Copy)]
pub enum PistonPart {
    Entity,
    State,
    Properties,
}

struct Pretty {
    indentation: String,
    result: Text,
    indent_depth: usize,
    depth: usize,
    piston: Option<PistonPart>,
}
#[inline]
fn is_numeric(t: &Tag) -> bool {
    matches!(
        t,
        Tag::Byte(_) | Tag::Short(_) | Tag::Int(_) | Tag::Long(_) | Tag::Float(_) | Tag::Double(_)
    )
}
impl Pretty {
    fn lit(&mut self, s: &str, color: Option<u32>) {
        let t = match color {
            Some(c) => Text::styled(s, Style::color(c)),
            None => Text::literal(s),
        };
        self.result.push(t);
    }
    fn number(&mut self, s: &str, suffix: &str) {
        self.lit(s, Some(text::GOLD));
        if !suffix.is_empty() {
            self.lit(suffix, Some(text::RED));
        }
    }
    fn quoted(&mut self, input: &str, color: u32) {
        let q = quote_and_escape(input);
        let (open, inner) = (&q[..1], &q[1..q.len() - 1]);
        self.lit(open, None);
        self.lit(inner, Some(color));
        self.lit(open, None);
    }
    fn array<T>(&mut self, prefix: &str, items: &[T], suffix: &str, fmt: impl Fn(&T, &mut String)) {
        self.lit("[", None);
        self.lit(prefix, Some(text::RED));
        self.lit(";", None);
        let mut buf = String::new();
        for (i, v) in items.iter().enumerate().take(128) {
            self.lit(" ", None);
            buf.clear();
            fmt(v, &mut buf);
            self.number(&buf, suffix);
            if i != items.len() - 1 {
                self.lit(",", None);
            }
        }
        if items.len() > 128 {
            self.lit("<...>", Some(text::GRAY));
        }
        self.lit("]", None);
    }
    fn sub(&mut self, tag: &Tag, indent: bool) {
        self.sub_with(tag, indent, None);
    }
    fn sub_with(&mut self, tag: &Tag, indent: bool, piston: Option<PistonPart>) {
        let previous = std::mem::replace(&mut self.piston, piston);
        if indent {
            self.indent_depth += 1;
        }
        self.depth += 1;
        self.visit(tag);
        if indent {
            self.indent_depth -= 1;
        }
        self.depth -= 1;
        self.piston = previous;
    }
    fn visit(&mut self, tag: &Tag) {
        match tag {
            Tag::End => {}
            Tag::Byte(v) => self.number(&v.to_string(), "b"),
            Tag::Short(v) => self.number(&v.to_string(), "s"),
            Tag::Int(v) => self.number(&v.to_string(), ""),
            Tag::Long(v) => self.number(&v.to_string(), "L"),
            Tag::Float(v) => self.number(&java_float(f32::from_bits(*v)), "f"),
            Tag::Double(v) => self.number(&java_double(f64::from_bits(*v)), "d"),
            Tag::String(s) => self.quoted(&string_of(s), text::GREEN),
            Tag::ByteArray(a) => self.array("B", a, "b", |b, buf| {
                let _ = std::fmt::Write::write_fmt(buf, format_args!("{}", *b as i8));
            }),
            Tag::IntArray(a) => self.array("I", a, "", |v, buf| {
                let _ = std::fmt::Write::write_fmt(buf, format_args!("{v}"));
            }),
            Tag::LongArray(a) => self.array("L", a, "L", |v, buf| {
                let _ = std::fmt::Write::write_fmt(buf, format_args!("{v}"));
            }),
            Tag::List(l) => self.list(l),
            Tag::Compound(c) => self.compound(c),
        }
    }
    fn list(&mut self, l: &[Tag]) {
        if l.is_empty() {
            self.lit("[", None);
            self.lit("]", None);
        } else if self.depth >= 64 {
            self.lit("[", None);
            self.lit("<...>", Some(text::GRAY));
            self.lit("]", None);
        } else if l.len() >= 8 || l.iter().all(is_numeric) {
            self.lit("[", None);
            for (i, t) in l.iter().enumerate() {
                if i != 0 {
                    self.lit(",", None);
                    self.lit(" ", None);
                }
                self.sub(t, false);
            }
            self.lit("]", None);
        } else {
            self.lit("[", None);
            if !self.indentation.is_empty() {
                self.lit("\n", None);
            }
            let entry = self.indentation.repeat(self.indent_depth + 1);
            let spacing = if self.indentation.is_empty() {
                " "
            } else {
                "\n"
            };
            for (i, t) in l.iter().enumerate().take(128) {
                self.lit(&entry, None);
                self.sub(t, true);
                if i != l.len() - 1 {
                    self.lit(",", None);
                    self.lit(spacing, None);
                }
            }
            if l.len() > 128 {
                self.lit(&entry, None);
                self.lit("<...>", Some(text::GRAY));
            }
            if !self.indentation.is_empty() {
                self.lit("\n", None);
                let close = self.indentation.repeat(self.indent_depth);
                self.lit(&close, None);
            }
            self.lit("]", None);
        }
    }
    fn compound(&mut self, c: &horizon_world::nbt::Compound) {
        if c.is_empty() {
            self.lit("{", None);
            self.lit("}", None);
        } else if self.depth >= 64 {
            self.lit("{", None);
            self.lit("<...>", Some(text::GRAY));
            self.lit("}", None);
        } else {
            self.lit("{", None);
            if !self.indentation.is_empty() {
                self.lit("\n", None);
            }
            let entry = self.indentation.repeat(self.indent_depth + 1);
            let spacing = if self.indentation.is_empty() {
                " "
            } else {
                "\n"
            };
            let n = c.len();
            let entries = match self.piston {
                Some(part) => piston_hash_order(c, part),
                None => java_hash_order(c),
            };
            for (i, (k, v)) in entries.into_iter().enumerate() {
                self.lit(&entry, None);
                let key = string_of(k);
                if !key.is_empty()
                    && key
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'.' | b'_' | b'+' | b'-'))
                {
                    self.lit(&key, Some(text::AQUA));
                } else {
                    self.quoted(&key, text::AQUA);
                }
                self.lit(":", None);
                self.lit(" ", None);
                let child = match (self.piston, key.as_str()) {
                    (Some(PistonPart::Entity), "blockState") => Some(PistonPart::State),
                    (Some(PistonPart::State), "properties") => Some(PistonPart::Properties),
                    _ => None,
                };
                self.sub_with(v, true, child);
                if i + 1 < n {
                    self.lit(",", None);
                    self.lit(spacing, None);
                }
            }
            if !self.indentation.is_empty() {
                self.lit("\n", None);
                let close = self.indentation.repeat(self.indent_depth);
                self.lit(&close, None);
            }
            self.lit("}", None);
        }
    }
}
#[inline]
fn hash_bucket(len: usize, key: &horizon_world::nbt::JavaString) -> usize {
    let mut capacity = 16usize;
    while len > capacity * 3 / 4 {
        capacity *= 2;
    }
    let h = string_of(key)
        .encode_utf16()
        .fold(0u32, |h, ch| h.wrapping_mul(31).wrapping_add(u32::from(ch)));
    ((h ^ (h >> 16)) as usize) & (capacity - 1)
}
fn piston_hash_order(
    c: &horizon_world::nbt::Compound,
    part: PistonPart,
) -> Vec<(&horizon_world::nbt::JavaString, &Tag)> {
    let mut entries: Vec<_> = c.iter().collect();
    match part {
        PistonPart::Entity => {
            // saveAdditional, then the base's components and saveMetadata.
            let len = c.len();
            entries.sort_by_cached_key(|(k, _)| {
                let rank = match string_of(k).as_str() {
                    "blockState" => 0,
                    "facing" => 1,
                    "progress" => 2,
                    "extending" => 3,
                    "source" => 4,
                    "components" => 5,
                    "id" => 6,
                    "x" => 7,
                    "y" => 8,
                    "z" => 9,
                    _ => 10,
                };
                (hash_bucket(len, k), rank)
            });
        }
        PistonPart::Properties => {
            // StateDefinition builds property codecs in sorted-name order.
            // DFU's nested map-pair encoder writes the second codec first.
            let len = c.len();
            let mut keyed: Vec<_> = entries
                .into_iter()
                .map(|(k, v)| (hash_bucket(len, k), k, v))
                .collect();
            keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(a.1)));
            return keyed.into_iter().map(|(_, k, v)| (k, v)).collect();
        }
        PistonPart::State => return java_hash_order(c),
    }
    entries
}
/// The iteration order of the `HashMap<String, Tag>` a `CompoundTag` holds,
/// for a map that grew to its size by insertion: buckets by
/// `HashMap.hash(String.hashCode())`, keys sharing a bucket in key order.
pub fn java_hash_order(
    c: &horizon_world::nbt::Compound,
) -> Vec<(&horizon_world::nbt::JavaString, &Tag)> {
    // Keys sharing a bucket iterate in insertion order: the order vanilla's
    // savers write them, as far as it is known here.
    let rank = |k: &horizon_world::nbt::JavaString| match string_of(k).as_str() {
        // ItemStack.CODEC.
        "id" => 0,
        "count" => 1,
        "components" => 2,
        // Entity.saveWithoutId.
        "Pos" => 3,
        "Motion" => 4,
        "Rotation" => 5,
        "fall_distance" => 6,
        "Fire" => 7,
        "Air" => 8,
        "OnGround" => 9,
        "Invulnerable" => 10,
        "PortalCooldown" => 11,
        "UUID" => 12,
        "CustomName" => 13,
        "CustomNameVisible" => 14,
        "Silent" => 15,
        "NoGravity" => 16,
        "Glowing" => 17,
        "TicksFrozen" => 18,
        "HasVisualFire" => 19,
        "Tags" => 20,
        "data" => 21,
        "Passengers" => 22,
        // LivingEntity.addAdditionalSaveData.
        "Health" => 23,
        "HurtTime" => 24,
        "DeathTime" => 25,
        "AbsorptionAmount" => 26,
        "current_impulse_context_reset_grace_time" => 27,
        "current_explosion_impact_pos" => 28,
        "attributes" => 29,
        "active_effects" => 30,
        "FallFlying" => 31,
        "sleeping_pos" => 32,
        "Brain" => 33,
        "equipment" => 34,
        // ArmorStand.
        "Invisible" => 35,
        "Small" => 36,
        "ShowArms" => 37,
        "DisabledSlots" => 38,
        "NoBasePlate" => 39,
        "Marker" => 40,
        "Pose" => 41,
        // BlockEntity.saveMetadata writes the position after the entity's data.
        "x" => 43,
        "y" => 44,
        "z" => 45,
        _ => 42,
    };
    let len = c.len();
    let mut entries: Vec<_> = c.iter().collect();
    entries.sort_by_cached_key(|(k, _)| (hash_bucket(len, k), rank(k)));
    entries
}
/// `NbtUtils.toPrettyComponent`: the coloured, unindented form.
pub fn pretty(tag: &Tag) -> Text {
    pretty_indented(tag, "")
}
pub fn pretty_indented(tag: &Tag, indentation: &str) -> Text {
    let mut p = Pretty {
        indentation: indentation.to_owned(),
        result: Text::empty(),
        indent_depth: 0,
        depth: 0,
        piston: None,
    };
    p.visit(tag);
    p.result
}
/// Command-only writer order; ordinary pretty printing keeps its existing policy.
pub fn pretty_piston(tag: &Tag, part: PistonPart) -> Text {
    let mut p = Pretty {
        indentation: String::new(),
        result: Text::empty(),
        indent_depth: 0,
        depth: 0,
        piston: Some(part),
    };
    p.visit(tag);
    p.result
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_world::nbt::parse_snbt;

    fn rt(s: &str) -> String {
        to_snbt(&parse_snbt(s).unwrap().0)
    }
    #[test]
    fn live_piston_writer_order_does_not_change_default_pretty() {
        let tag = parse_snbt(
            r#"{id:"minecraft:piston",blockState:{id:"minecraft:piston_head",properties:{facing:"east",short:"false",type:"normal"}},components:{},x:1,y:100,z:0,facing:5b,progress:0.0f,source:1b,extending:1b}"#,
        ).unwrap().0;
        let ordinary = r#"{blockState: {id: "minecraft:piston_head", properties: {facing: "east", short: "false", type: "normal"}}, components: {}, x: 1, facing: 5b, progress: 0.0f, y: 100, z: 0, id: "minecraft:piston", source: 1b, extending: 1b}"#;
        assert_eq!(pretty(&tag).plain(), ordinary);
        assert_eq!(
            pretty_piston(&tag, PistonPart::Entity).plain(),
            r#"{blockState: {id: "minecraft:piston_head", properties: {short: "false", facing: "east", type: "normal"}}, components: {}, x: 1, facing: 5b, progress: 0.0f, y: 100, z: 0, source: 1b, id: "minecraft:piston", extending: 1b}"#,
        );
        let state = tag.get("blockState").unwrap();
        assert_eq!(
            pretty_piston(state, PistonPart::State).plain(),
            r#"{id: "minecraft:piston_head", properties: {short: "false", facing: "east", type: "normal"}}"#,
        );
        let props = state.get("properties").unwrap();
        assert_eq!(
            pretty_piston(props, PistonPart::Properties).plain(),
            r#"{short: "false", facing: "east", type: "normal"}"#,
        );
        assert_eq!(
            pretty(props).plain(),
            r#"{facing: "east", short: "false", type: "normal"}"#
        );
        assert_eq!(pretty(&tag).plain(), ordinary);
    }
    #[test]
    fn compact_form_matches_vanilla() {
        assert_eq!(
            rt("{b:1b,a:\"x\",c:[1,2],d:1.5f,e:2d,f:3L,g:4s}"),
            "{a:\"x\",b:1b,c:[1,2],d:1.5f,e:2.0d,f:3L,g:4s}"
        );
        assert_eq!(rt("{\"a b\":1}"), "{\"a b\":1}");
        assert_eq!(rt("{true:1}"), "{\"true\":1}");
        assert_eq!(rt("[B;1b,2b]"), "[B;1B,2B]");
        assert_eq!(rt("[I;1,2]"), "[I;1,2]");
        assert_eq!(rt("[L;1L]"), "[L;1L]");
        assert_eq!(quote_and_escape("say \"hi\""), "'say \"hi\"'");
        assert_eq!(quote_and_escape("it's \"x\""), "\"it's \\\"x\\\"\"");
        assert_eq!(quote_and_escape("a\nb\\"), "\"a\\nb\\\\\"");
    }
    #[test]
    fn java_number_text() {
        assert_eq!(java_double(1.0), "1.0");
        assert_eq!(java_double(0.1), "0.1");
        assert_eq!(java_double(1.0e7), "1.0E7");
        assert_eq!(java_double(12345678.9), "1.23456789E7");
        assert_eq!(java_double(0.0001), "1.0E-4");
        assert_eq!(java_double(-3.5), "-3.5");
        assert_eq!(java_float(0.3), "0.3");
        assert_eq!(java_float(100.0), "100.0");
        assert_eq!(java_double(f64::NAN), "NaN");
    }
    #[test]
    fn pretty_form_is_coloured_without_changing_text() {
        let tag = parse_snbt("{Pos:[1.5d,2.0d],id:\"minecraft:pig\",n:3b}")
            .unwrap()
            .0;
        let t = pretty(&tag);
        assert_eq!(
            t.plain(),
            "{Pos: [1.5d, 2.0d], id: \"minecraft:pig\", n: 3b}"
        );
        // keys aqua, strings green, numbers gold.
        let colors: Vec<_> = t.spans.iter().filter_map(|s| s.style.color).collect();
        assert!(colors.contains(&text::AQUA));
        assert!(colors.contains(&text::GREEN));
        assert!(colors.contains(&text::GOLD));
        let long = parse_snbt("{l:[{a:1},{b:2}]}").unwrap().0;
        assert_eq!(pretty(&long).plain(), "{l: [{a: 1}, {b: 2}]}");
    }
}
