use {
    crate::act_array::ActArray,
    std::{any::TypeId, collections::HashMap},
};

pub trait ParseInput: Sized {
    fn parse_input(s: &str) -> Option<Self>;
}

macro_rules! impl_for_int {
    ($($t:ty),*) => {
        $(
            impl ParseInput for $t {
                fn parse_input(s: &str) -> Option<Self> {
                    let s = s.trim();

                    if let Some(hex) = s.strip_prefix("0x") {
                        return <$t>::from_str_radix(hex, 16).ok();
                    }
                    s.parse::<$t>().ok()
                }
            }
        )*
    };
}

macro_rules! impl_for_other {
    ($($t:ty),*) => {
        $(
            impl ParseInput for $t {
                fn parse_input(s: &str) -> Option<Self> {
                    let s = s.trim();

                    s.parse::<$t>().ok()
                }
            }
        )*
    };
}

impl_for_int!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);
impl_for_other!(f32, f64, ActArray);

pub struct ParseRegistry {
    registry: HashMap<TypeId, CanParseFn>,
}

type CanParseFn = fn(&str) -> bool;

impl ParseRegistry {
    pub fn init() -> Self {
        let mut reg = Self {
            registry: HashMap::new(),
        };
        reg.register_all();
        reg
    }

    pub fn can_parse(&self, type_id: TypeId, s: &str) -> bool {
        self.registry.get(&type_id).map(|f| f(s)).unwrap_or(false)
    }

    fn register_all(&mut self) {
        self.register::<u8>();
        self.register::<u16>();
        self.register::<u32>();
        self.register::<u64>();
        self.register::<usize>();
        self.register::<i8>();
        self.register::<i16>();
        self.register::<i32>();
        self.register::<i64>();
        self.register::<isize>();

        self.register::<f32>();
        self.register::<f64>();
        self.register::<ActArray>();
    }

    fn register<T>(&mut self)
    where
        T: ParseInput + 'static,
    {
        self.registry
            .insert(TypeId::of::<T>(), |s| T::parse_input(s).is_some());
    }
}

pub fn title_case_from_pascal_case(string: &str) -> String {
    /// Words that read as acronyms: `DisableAi` is "Disable AI".
    const ACRONYMS: &[&str] = &["Ai", "Dlc", "Fp", "Fps", "Hp", "Hud", "Npc", "Rfbs"];
    let mut formatted = String::with_capacity(string.len() + 4);
    let mut word = String::new();
    let flush = |word: &mut String, formatted: &mut String| {
        if word.is_empty() {
            return;
        }
        if !formatted.is_empty() {
            formatted.push(' ');
        }
        if ACRONYMS.contains(&word.as_str()) {
            formatted.push_str(&word.to_ascii_uppercase());
        } else {
            formatted.push_str(word);
        }
        word.clear();
    };
    for ch in string.chars() {
        if ch.is_uppercase() {
            flush(&mut word, &mut formatted);
        }
        word.push(ch);
    }
    flush(&mut word, &mut formatted);
    formatted
}

#[cfg(test)]
mod tests {
    #[test]
    fn title_case_keeps_acronyms() {
        use super::title_case_from_pascal_case as t;
        assert_eq!(t("DisableAi"), "Disable AI");
        assert_eq!(t("FpsCap"), "FPS Cap");
        assert_eq!(t("SetRfbsOnLoad"), "Set RFBS On Load");
        assert_eq!(t("AiRepeatAct"), "AI Repeat Act");
        assert_eq!(t("Aim"), "Aim");
    }
}
