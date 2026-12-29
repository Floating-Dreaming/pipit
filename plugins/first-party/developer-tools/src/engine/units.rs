//! Bounded unit and currency conversions shared by the host and plugin packages.

const MAX_QUERY_BYTES: usize = 256;
const MAX_QUERY_CHARS: usize = 128;
const MAX_ABS_VALUE: f64 = 1e15;
const OUTPUT_DECIMALS: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Conversion {
    pub input: String,
    pub output: String,
    pub detail: String,
}

pub fn convert(query: &str) -> Option<Conversion> {
    if query.len() > MAX_QUERY_BYTES
        || query.chars().count() > MAX_QUERY_CHARS
        || query.chars().any(char::is_control)
    {
        return None;
    }

    let input = query.trim();
    if input.is_empty() {
        return None;
    }

    let normalized = normalize_query(input);
    let (leading_currency, numeric_input) = match split_leading_currency(&normalized) {
        Some((currency, rest)) => (Some(currency), rest),
        None => (None, normalized.as_str()),
    };
    let (value, remainder) = parse_number_prefix(numeric_input)?;
    if !value.is_finite() || value == 0.0 || value.abs() > MAX_ABS_VALUE {
        return None;
    }

    let (source, target) = match leading_currency {
        Some(currency) => split_prefixed_conversion(remainder, currency)?,
        None => split_conversion(remainder)?,
    };
    if source.dimension() != target.dimension() {
        return None;
    }

    let converted = convert_value(value, source, target)?;
    if !converted.is_finite() || converted == 0.0 || converted.abs() > MAX_ABS_VALUE {
        return None;
    }

    let value_text = format_number(value)?;
    let result_text = format_number(converted)?;
    let output = format!("{result_text} {}", target.display());
    let mut detail = format!("{value_text} {} = {output}", source.display());
    if source.dimension() == Dimension::Currency {
        detail.push_str(" · ECB 参考汇率 2026-12-18 快照 · 非实时交易价");
    }

    Some(Conversion {
        input: input.to_owned(),
        output,
        detail,
    })
}

/// A guiding result for bare currency intent such as 「汇率」「汇率 美元」 or
/// 「exchange rate usd」 (without a leading amount). Enter fills the example
/// query so the user can convert immediately.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrencyGuide {
    pub title: String,
    pub detail: String,
    pub example: String,
}

pub fn currency_guide(query: &str) -> Option<CurrencyGuide> {
    if query.len() > MAX_QUERY_BYTES
        || query.chars().count() > MAX_QUERY_CHARS
        || query.chars().any(char::is_control)
    {
        return None;
    }

    let input = query.trim();
    if input.is_empty() {
        return None;
    }
    let normalized = normalize_query(input);
    let rest = strip_currency_intent(&normalized);
    let currency = match rest {
        Some("") => None,
        Some(rest) => match parse_unit(rest) {
            Some(UnitId::Currency(code)) if code != CurrencyCode::Cny => Some(code),
            _ => return None,
        },
        None => None,
    };
    if rest.is_none() {
        // Bare currency name, e.g. the keyword-stripped 「汇率 美元」 arrives as 「美元」.
        return match parse_unit(&normalized) {
            Some(UnitId::Currency(code)) => {
                build_currency_guide((code != CurrencyCode::Cny).then_some(code))
            }
            _ => None,
        };
    }

    build_currency_guide(currency)
}

fn strip_currency_intent(normalized: &str) -> Option<&str> {
    const PREFIXES: &[&str] = &[
        "汇率换算",
        "汇率转换",
        "汇率",
        "exchange rate",
        "exchange",
        "外汇",
    ];
    for prefix in PREFIXES {
        let Some(after) = normalized.strip_prefix(prefix) else {
            continue;
        };
        if prefix.is_ascii()
            && matches!(after.chars().next(), Some(character) if character.is_ascii_alphanumeric())
        {
            continue;
        }
        return Some(after.trim());
    }
    None
}

fn build_currency_guide(currency: Option<CurrencyCode>) -> Option<CurrencyGuide> {
    let cny_per_eur = CurrencyCode::Cny.per_eur();
    let Some(code) = currency else {
        let rate = format_number(cny_per_eur / CurrencyCode::Usd.per_eur())?;
        return Some(CurrencyGuide {
            title: "汇率换算".to_owned(),
            detail: format!(
                "1 美元 ≈ {rate} 人民币 · 支持美元/欧元/日元/英镑/港币等 · 输入示例：100 美元 转 人民币 · ECB 参考汇率 2026-12-18 快照"
            ),
            example: "100 美元 转 人民币".to_owned(),
        });
    };
    let rate = format_number(cny_per_eur / code.per_eur())?;
    let name = code.chinese_name();
    Some(CurrencyGuide {
        title: format!("汇率换算 · {name} → 人民币"),
        detail: format!(
            "1 {name} ≈ {rate} 人民币 · 输入示例：100 {name} 转 人民币 · ECB 参考汇率 2026-12-18 快照 · 非实时交易价"
        ),
        example: format!("100 {name} 转 人民币"),
    })
}

fn normalize_query(input: &str) -> String {
    let mut normalized = String::with_capacity(input.len());
    let mut pending_space = false;

    for character in input.chars() {
        let character = match character {
            '０'..='９' => char::from(b'0' + (character as u32 - '０' as u32) as u8),
            'Ａ'..='Ｚ' => char::from(b'A' + (character as u32 - 'Ａ' as u32) as u8),
            'ａ'..='ｚ' => char::from(b'a' + (character as u32 - 'ａ' as u32) as u8),
            '＋' => '+',
            '－' | '−' => '-',
            '．' => '.',
            '／' => '/',
            '℃' => {
                normalized.push_str("°c");
                continue;
            }
            '℉' => {
                normalized.push_str("°f");
                continue;
            }
            'º' => '°',
            character if character.is_whitespace() => {
                pending_space = !normalized.is_empty();
                continue;
            }
            character => character,
        };

        if pending_space {
            normalized.push(' ');
            pending_space = false;
        }
        normalized.push(character.to_ascii_lowercase());
    }

    normalized
}

fn parse_number_prefix(input: &str) -> Option<(f64, &str)> {
    let mut end = 0;
    let mut seen_digit = false;
    let mut seen_dot = false;
    let mut seen_sign = false;

    for (index, character) in input.char_indices() {
        if index == 0 && matches!(character, '+' | '-') {
            seen_sign = true;
            end = index + character.len_utf8();
            continue;
        }

        if character.is_ascii_digit() {
            seen_digit = true;
            end = index + character.len_utf8();
            continue;
        }

        if character == '.' && !seen_dot {
            seen_dot = true;
            end = index + character.len_utf8();
            continue;
        }

        break;
    }

    if !seen_digit || end == 0 {
        return None;
    }
    if seen_sign && end == 1 {
        return None;
    }

    let number_text = input.get(..end)?;
    if number_text.ends_with('.') {
        return None;
    }

    let value = number_text.parse::<f64>().ok()?;
    Some((value, input.get(end..)?))
}

fn split_leading_currency(input: &str) -> Option<(UnitId, &str)> {
    let first = input.chars().next()?;
    if !matches!(first, '$' | '€' | '£' | '¥' | '￥' | '₺' | '₹' | '₩') {
        return None;
    }
    let source = parse_unit(&first.to_string())?;
    Some((source, input.get(first.len_utf8()..)?))
}

fn split_prefixed_conversion(remainder: &str, source: UnitId) -> Option<(UnitId, UnitId)> {
    let remainder = remainder.trim();
    for (start, end) in connector_spans(remainder) {
        if start != 0 {
            continue;
        }
        let right = remainder.get(end..)?.trim();
        let Some(target) = parse_unit(right) else {
            continue;
        };
        if source.dimension() == target.dimension() {
            return Some((source, target));
        }
    }
    None
}

fn split_conversion(remainder: &str) -> Option<(UnitId, UnitId)> {
    let remainder = remainder.trim();
    if remainder.is_empty() {
        return None;
    }

    for (start, end) in connector_spans(remainder) {
        let left = remainder.get(..start)?.trim();
        let right = remainder.get(end..)?.trim();
        if left.is_empty() || right.is_empty() {
            continue;
        }

        let Some(source) = parse_unit(left) else {
            continue;
        };
        let Some(target) = parse_unit(right) else {
            continue;
        };
        if source.dimension() == target.dimension() {
            return Some((source, target));
        }
    }

    None
}

fn connector_spans(input: &str) -> Vec<(usize, usize)> {
    const CONNECTORS: &[&str] = &[
        "换算成",
        "转换成",
        "换算到",
        "换算为",
        "转换",
        "换算",
        "换为",
        "转为",
        "换成",
        "into",
        "to",
        "in",
        "as",
        "->",
        "=>",
        "→",
        "转",
        "=",
    ];

    let mut spans = Vec::new();
    for connector in CONNECTORS {
        for (start, _) in input.match_indices(connector) {
            let end = start + connector.len();
            if connector.is_ascii()
                && connector
                    .chars()
                    .all(|character| character.is_ascii_alphabetic())
                && !has_word_boundaries(input, start, end)
            {
                continue;
            }
            spans.push((start, end));
        }
    }

    spans.sort_by(|left, right| {
        left.0.cmp(&right.0).then_with(|| {
            right
                .1
                .saturating_sub(right.0)
                .cmp(&left.1.saturating_sub(left.0))
        })
    });
    spans.dedup();
    spans
}

fn has_word_boundaries(input: &str, start: usize, end: usize) -> bool {
    let before_is_boundary = input
        .get(..start)
        .and_then(|prefix| prefix.chars().next_back())
        .is_none_or(|character| !character.is_ascii_alphanumeric() && character != '_');
    let after_is_boundary = input
        .get(end..)
        .and_then(|suffix| suffix.chars().next())
        .is_none_or(|character| !character.is_ascii_alphanumeric() && character != '_');
    before_is_boundary && after_is_boundary
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dimension {
    Length,
    Mass,
    Temperature,
    Data,
    Speed,
    Time,
    Volume,
    Currency,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CurrencyCode {
    Eur,
    Usd,
    Jpy,
    Czk,
    Dkk,
    Gbp,
    Huf,
    Pln,
    Ron,
    Sek,
    Chf,
    Isk,
    Nok,
    Try,
    Aud,
    Brl,
    Cad,
    Cny,
    Hkd,
    Idr,
    Ils,
    Inr,
    Krw,
    Mxn,
    Myr,
    Nzd,
    Php,
    Sgd,
    Thb,
    Zar,
}

impl CurrencyCode {
    fn code(self) -> &'static str {
        match self {
            Self::Eur => "EUR",
            Self::Usd => "USD",
            Self::Jpy => "JPY",
            Self::Czk => "CZK",
            Self::Dkk => "DKK",
            Self::Gbp => "GBP",
            Self::Huf => "HUF",
            Self::Pln => "PLN",
            Self::Ron => "RON",
            Self::Sek => "SEK",
            Self::Chf => "CHF",
            Self::Isk => "ISK",
            Self::Nok => "NOK",
            Self::Try => "TRY",
            Self::Aud => "AUD",
            Self::Brl => "BRL",
            Self::Cad => "CAD",
            Self::Cny => "CNY",
            Self::Hkd => "HKD",
            Self::Idr => "IDR",
            Self::Ils => "ILS",
            Self::Inr => "INR",
            Self::Krw => "KRW",
            Self::Mxn => "MXN",
            Self::Myr => "MYR",
            Self::Nzd => "NZD",
            Self::Php => "PHP",
            Self::Sgd => "SGD",
            Self::Thb => "THB",
            Self::Zar => "ZAR",
        }
    }

    fn per_eur(self) -> f64 {
        match self {
            Self::Eur => 1.0,
            Self::Usd => 1.0704,
            Self::Jpy => 172.87,
            Self::Czk => 24.500,
            Self::Dkk => 7.4756,
            Self::Gbp => 0.83648,
            Self::Huf => 365.70,
            Self::Pln => 4.4383,
            Self::Ron => 5.3497,
            Self::Sek => 11.2830,
            Self::Chf => 0.9293,
            Self::Isk => 136.40,
            Self::Nok => 10.7000,
            Self::Try => 55.0372,
            Self::Aud => 1.6548,
            Self::Brl => 6.0752,
            Self::Cad => 1.5453,
            Self::Cny => 7.1757,
            Self::Hkd => 8.3868,
            Self::Idr => 19717.36,
            Self::Ils => 3.5508,
            Self::Inr => 98.8130,
            Self::Krw => 1439.74,
            Self::Mxn => 21.3959,
            Self::Myr => 4.4807,
            Self::Nzd => 1.9989,
            Self::Php => 68.660,
            Self::Sgd => 1.3933,
            Self::Thb => 36.608,
            Self::Zar => 18.9676,
        }
    }

    fn chinese_name(self) -> &'static str {
        match self {
            Self::Eur => "欧元",
            Self::Usd => "美元",
            Self::Jpy => "日元",
            Self::Czk => "捷克克朗",
            Self::Dkk => "丹麦克朗",
            Self::Gbp => "英镑",
            Self::Huf => "匈牙利福林",
            Self::Pln => "波兰兹罗提",
            Self::Ron => "罗马尼亚列伊",
            Self::Sek => "瑞典克朗",
            Self::Chf => "瑞士法郎",
            Self::Isk => "冰岛克朗",
            Self::Nok => "挪威克朗",
            Self::Try => "土耳其里拉",
            Self::Aud => "澳元",
            Self::Brl => "巴西雷亚尔",
            Self::Cad => "加元",
            Self::Cny => "人民币",
            Self::Hkd => "港币",
            Self::Idr => "印尼盾",
            Self::Ils => "以色列谢克尔",
            Self::Inr => "印度卢比",
            Self::Krw => "韩元",
            Self::Mxn => "墨西哥比索",
            Self::Myr => "马来西亚林吉特",
            Self::Nzd => "新西兰元",
            Self::Php => "菲律宾比索",
            Self::Sgd => "新加坡元",
            Self::Thb => "泰铢",
            Self::Zar => "南非兰特",
        }
    }

    fn from_alias(key: &str) -> Option<Self> {
        Some(match key {
            "eur" | "€" | "欧元" => Self::Eur,
            "usd" | "$" | "美元" | "美金" | "刀" => Self::Usd,
            "jpy" | "日元" | "日圆" => Self::Jpy,
            "czk" | "捷克克朗" => Self::Czk,
            "dkk" | "丹麦克朗" => Self::Dkk,
            "gbp" | "£" | "英镑" => Self::Gbp,
            "huf" | "匈牙利福林" => Self::Huf,
            "pln" | "波兰兹罗提" => Self::Pln,
            "ron" | "罗马尼亚列伊" => Self::Ron,
            "sek" | "瑞典克朗" => Self::Sek,
            "chf" | "瑞士法郎" | "瑞郎" => Self::Chf,
            "isk" | "冰岛克朗" => Self::Isk,
            "nok" | "挪威克朗" => Self::Nok,
            "try" | "₺" | "土耳其里拉" | "里拉" => Self::Try,
            "aud" | "澳元" | "澳币" => Self::Aud,
            "brl" | "巴西雷亚尔" | "雷亚尔" => Self::Brl,
            "cad" | "加元" | "加币" | "加拿大元" => Self::Cad,
            "cny" | "rmb" | "¥" | "￥" | "人民币" | "元" => Self::Cny,
            "hkd" | "港币" | "港元" => Self::Hkd,
            "idr" | "印尼盾" | "印度尼西亚盾" => Self::Idr,
            "ils" | "以色列谢克尔" | "谢克尔" => Self::Ils,
            "inr" | "₹" | "印度卢比" => Self::Inr,
            "krw" | "₩" | "韩元" | "韩币" => Self::Krw,
            "mxn" | "墨西哥比索" => Self::Mxn,
            "myr" | "马来西亚林吉特" | "马币" => Self::Myr,
            "nzd" | "新西兰元" | "纽币" => Self::Nzd,
            "php" | "菲律宾比索" => Self::Php,
            "sgd" | "新加坡元" | "新币" => Self::Sgd,
            "thb" | "泰铢" => Self::Thb,
            "zar" | "南非兰特" => Self::Zar,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TemperatureScale {
    Celsius,
    Fahrenheit,
    Kelvin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnitId {
    Millimeter,
    Centimeter,
    Meter,
    Kilometer,
    Inch,
    Foot,
    Mile,
    Gram,
    Kilogram,
    Ounce,
    Pound,
    Celsius,
    Fahrenheit,
    Kelvin,
    Byte,
    Kilobyte,
    Megabyte,
    Gigabyte,
    Terabyte,
    MetersPerSecond,
    KilometersPerHour,
    MilesPerHour,
    Second,
    Minute,
    Hour,
    Day,
    Milliliter,
    Liter,
    GallonUs,
    Currency(CurrencyCode),
}

impl UnitId {
    fn dimension(self) -> Dimension {
        match self {
            Self::Millimeter
            | Self::Centimeter
            | Self::Meter
            | Self::Kilometer
            | Self::Inch
            | Self::Foot
            | Self::Mile => Dimension::Length,
            Self::Gram | Self::Kilogram | Self::Ounce | Self::Pound => Dimension::Mass,
            Self::Celsius | Self::Fahrenheit | Self::Kelvin => Dimension::Temperature,
            Self::Byte | Self::Kilobyte | Self::Megabyte | Self::Gigabyte | Self::Terabyte => {
                Dimension::Data
            }
            Self::MetersPerSecond | Self::KilometersPerHour | Self::MilesPerHour => {
                Dimension::Speed
            }
            Self::Second | Self::Minute | Self::Hour | Self::Day => Dimension::Time,
            Self::Milliliter | Self::Liter | Self::GallonUs => Dimension::Volume,
            Self::Currency(_) => Dimension::Currency,
        }
    }

    fn factor(self) -> f64 {
        match self {
            Self::Millimeter => 0.001,
            Self::Centimeter => 0.01,
            Self::Meter => 1.0,
            Self::Kilometer => 1_000.0,
            Self::Inch => 0.0254,
            Self::Foot => 0.3048,
            Self::Mile => 1_609.344,
            Self::Gram => 1.0,
            Self::Kilogram => 1_000.0,
            Self::Ounce => 28.349_523_125,
            Self::Pound => 453.592_37,
            Self::Byte => 1.0,
            Self::Kilobyte => 1_024.0,
            Self::Megabyte => 1_048_576.0,
            Self::Gigabyte => 1_073_741_824.0,
            Self::Terabyte => 1_099_511_627_776.0,
            Self::MetersPerSecond => 1.0,
            Self::KilometersPerHour => 1_000.0 / 3_600.0,
            Self::MilesPerHour => 0.447_04,
            Self::Second => 1.0,
            Self::Minute => 60.0,
            Self::Hour => 3_600.0,
            Self::Day => 86_400.0,
            Self::Milliliter => 0.001,
            Self::Liter => 1.0,
            Self::GallonUs => 3.785_411_784,
            Self::Celsius | Self::Fahrenheit | Self::Kelvin => 1.0,
            Self::Currency(code) => 1.0 / code.per_eur(),
        }
    }

    fn display(self) -> &'static str {
        match self {
            Self::Millimeter => "mm",
            Self::Centimeter => "cm",
            Self::Meter => "m",
            Self::Kilometer => "km",
            Self::Inch => "in",
            Self::Foot => "ft",
            Self::Mile => "mi",
            Self::Gram => "g",
            Self::Kilogram => "kg",
            Self::Ounce => "oz",
            Self::Pound => "lb",
            Self::Celsius => "°C",
            Self::Fahrenheit => "°F",
            Self::Kelvin => "K",
            Self::Byte => "B",
            Self::Kilobyte => "KB",
            Self::Megabyte => "MB",
            Self::Gigabyte => "GB",
            Self::Terabyte => "TB",
            Self::MetersPerSecond => "m/s",
            Self::KilometersPerHour => "km/h",
            Self::MilesPerHour => "mph",
            Self::Second => "s",
            Self::Minute => "min",
            Self::Hour => "h",
            Self::Day => "day",
            Self::Milliliter => "ml",
            Self::Liter => "L",
            Self::GallonUs => "gal",
            Self::Currency(code) => code.code(),
        }
    }

    fn temperature_scale(self) -> Option<TemperatureScale> {
        match self {
            Self::Celsius => Some(TemperatureScale::Celsius),
            Self::Fahrenheit => Some(TemperatureScale::Fahrenheit),
            Self::Kelvin => Some(TemperatureScale::Kelvin),
            _ => None,
        }
    }
}

fn parse_unit(text: &str) -> Option<UnitId> {
    let key = normalize_unit(text);
    Some(match key.as_str() {
        "mm" | "毫米" => UnitId::Millimeter,
        "cm" | "厘米" | "公分" => UnitId::Centimeter,
        "m" | "米" | "公尺" => UnitId::Meter,
        "km" | "千米" | "公里" => UnitId::Kilometer,
        "in" | "inch" | "inches" | "英寸" => UnitId::Inch,
        "ft" | "foot" | "feet" | "英尺" => UnitId::Foot,
        "mi" | "mile" | "miles" | "英里" => UnitId::Mile,
        "g" | "gram" | "grams" | "克" => UnitId::Gram,
        "kg" | "kilogram" | "kilograms" | "千克" | "公斤" => UnitId::Kilogram,
        "oz" | "ounce" | "ounces" | "盎司" => UnitId::Ounce,
        "lb" | "lbs" | "pound" | "pounds" | "磅" => UnitId::Pound,
        "c" | "°c" | "摄氏" | "摄氏度" => UnitId::Celsius,
        "f" | "°f" | "华氏" | "华氏度" => UnitId::Fahrenheit,
        "k" | "kelvin" | "开尔文" | "开氏" | "开尔文度" => UnitId::Kelvin,
        "b" | "byte" | "bytes" | "字节" => UnitId::Byte,
        "kb" | "kib" | "kilobyte" | "kilobytes" | "千字节" => UnitId::Kilobyte,
        "mb" | "mib" | "megabyte" | "megabytes" | "兆字节" => UnitId::Megabyte,
        "gb" | "gib" | "gigabyte" | "gigabytes" | "吉字节" => UnitId::Gigabyte,
        "tb" | "tib" | "terabyte" | "terabytes" | "太字节" => UnitId::Terabyte,
        "m/s" | "mps" | "米/秒" | "米每秒" => UnitId::MetersPerSecond,
        "km/h" | "kmh" | "kph" | "千米/小时" | "公里/小时" | "千米每小时" | "公里每小时" => {
            UnitId::KilometersPerHour
        }
        "mph" | "mi/h" | "英里/小时" | "英里每小时" => UnitId::MilesPerHour,
        "s" | "sec" | "secs" | "second" | "seconds" | "秒" | "秒钟" => UnitId::Second,
        "min" | "mins" | "minute" | "minutes" | "分钟" | "分" => UnitId::Minute,
        "h" | "hr" | "hrs" | "hour" | "hours" | "小时" | "时" => UnitId::Hour,
        "d" | "day" | "days" | "天" | "日" => UnitId::Day,
        "ml" | "milliliter" | "milliliters" | "毫升" => UnitId::Milliliter,
        "l" | "liter" | "liters" | "litre" | "litres" | "升" => UnitId::Liter,
        "gal" | "gallon" | "gallons" | "usgal" | "us-gallon" | "加仑" | "美制加仑" | "美加仑" => {
            UnitId::GallonUs
        }
        other => UnitId::Currency(CurrencyCode::from_alias(other)?),
    })
}

fn normalize_unit(text: &str) -> String {
    let mut key = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_whitespace() {
            continue;
        }
        match character {
            '℃' => key.push_str("°c"),
            '℉' => key.push_str("°f"),
            'º' => key.push('°'),
            '／' => key.push('/'),
            '０'..='９' => {
                key.push(char::from(b'0' + (character as u32 - '０' as u32) as u8));
            }
            'Ａ'..='Ｚ' => {
                key.push(char::from(b'A' + (character as u32 - 'Ａ' as u32) as u8));
            }
            'ａ'..='ｚ' => {
                key.push(char::from(b'a' + (character as u32 - 'ａ' as u32) as u8));
            }
            character => key.push(character.to_ascii_lowercase()),
        }
    }
    key
}

fn convert_value(value: f64, source: UnitId, target: UnitId) -> Option<f64> {
    if source.dimension() != target.dimension() {
        return None;
    }

    if let (Some(source_scale), Some(target_scale)) =
        (source.temperature_scale(), target.temperature_scale())
    {
        let kelvin = to_kelvin(value, source_scale)?;
        let converted = from_kelvin(kelvin, target_scale);
        return finite_nonzero(converted);
    }

    let base = finite_nonzero(value * source.factor())?;
    finite_nonzero(base / target.factor())
}

fn to_kelvin(value: f64, scale: TemperatureScale) -> Option<f64> {
    let kelvin = match scale {
        TemperatureScale::Celsius => value + 273.15,
        TemperatureScale::Fahrenheit => (value + 459.67) * 5.0 / 9.0,
        TemperatureScale::Kelvin => value,
    };
    if !kelvin.is_finite() || kelvin < 0.0 {
        None
    } else {
        Some(kelvin)
    }
}

fn from_kelvin(kelvin: f64, scale: TemperatureScale) -> f64 {
    match scale {
        TemperatureScale::Celsius => kelvin - 273.15,
        TemperatureScale::Fahrenheit => kelvin * 9.0 / 5.0 - 459.67,
        TemperatureScale::Kelvin => kelvin,
    }
}

fn finite_nonzero(value: f64) -> Option<f64> {
    (value.is_finite() && value != 0.0 && value.abs() <= MAX_ABS_VALUE).then_some(value)
}

fn format_number(value: f64) -> Option<String> {
    if !value.is_finite() || value == 0.0 {
        return None;
    }

    let formatted = format!("{value:.OUTPUT_DECIMALS$}");
    let trimmed = formatted
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned();
    if trimmed == "-0" || trimmed.is_empty() {
        return None;
    }
    Some(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(query: &str) -> Option<String> {
        convert(query).map(|conversion| conversion.output)
    }

    #[test]
    fn currency_guide_handles_bare_intent() {
        let bare = currency_guide("汇率").unwrap();
        assert!(bare.detail.contains("1 美元"));
        assert_eq!(bare.example, "100 美元 转 人民币");
        let usd = currency_guide("汇率 美元").unwrap();
        assert!(usd.title.contains("美元"));
        assert!(usd.detail.contains("1 美元 ≈"));
        assert_eq!(usd.example, "100 美元 转 人民币");
        let code = currency_guide("汇率 usd").unwrap();
        assert!(code.detail.contains("1 美元 ≈"));
        assert_eq!(code.example, "100 美元 转 人民币");
        assert!(currency_guide("人民币").unwrap().title.contains("汇率换算"));
        let english = currency_guide("exchange rate eur").unwrap();
        assert!(english.title.contains("欧元"));
        assert!(convert(&usd.example).is_some());
        assert!(currency_guide("汇率 比特币").is_none());
        assert!(currency_guide("10 km to mi").is_none());
    }

    #[test]
    fn converts_length_units() {
        assert_eq!(output("10 km to mi").as_deref(), Some("6.2137 mi"));
        assert_eq!(output("1 m in cm").as_deref(), Some("100 cm"));
        assert_eq!(output("12 in to ft").as_deref(), Some("1 ft"));
        assert_eq!(output("1 mi to km").as_deref(), Some("1.6093 km"));
        assert_eq!(output("25 mm to cm").as_deref(), Some("2.5 cm"));
    }

    #[test]
    fn converts_mass_units() {
        assert_eq!(output("1 kg in lb").as_deref(), Some("2.2046 lb"));
        assert_eq!(output("16 oz to lb").as_deref(), Some("1 lb"));
        assert_eq!(output("500 g to kg").as_deref(), Some("0.5 kg"));
    }

    #[test]
    fn converts_temperature_celsius_and_fahrenheit() {
        assert_eq!(output("100 c to f").as_deref(), Some("212 °F"));
        assert_eq!(output("33 f to c").as_deref(), Some("0.5556 °C"));
        assert_eq!(output("20°C 转 华氏").as_deref(), Some("68 °F"));
        assert_eq!(output("1°C to K").as_deref(), Some("274.15 K"));
    }

    #[test]
    fn converts_negative_temperatures_and_rejects_below_absolute_zero() {
        assert_eq!(output("-40 c to f").as_deref(), Some("-40 °F"));
        assert_eq!(output("-273 c to k").as_deref(), Some("0.15 K"));
        assert_eq!(output("-458 f to k").as_deref(), Some("0.9278 K"));
        assert_eq!(convert("-273.15 c to k"), None);
        assert_eq!(convert("-459.67 f to k"), None);
        assert_eq!(convert("-273.16 c to k"), None);
        assert_eq!(convert("-459.68 f to c"), None);
        assert_eq!(convert("-1 k to c"), None);
    }

    #[test]
    fn converts_data_using_binary_multiples() {
        assert_eq!(output("1 KB to B").as_deref(), Some("1024 B"));
        assert_eq!(output("1 MB to KB").as_deref(), Some("1024 KB"));
        assert_eq!(output("1 GB to MB").as_deref(), Some("1024 MB"));
        assert_eq!(output("1 TB to GB").as_deref(), Some("1024 GB"));
        assert_eq!(output("2048 B to KB").as_deref(), Some("2 KB"));
    }

    #[test]
    fn converts_speed_units() {
        assert_eq!(output("36 km/h to m/s").as_deref(), Some("10 m/s"));
        assert_eq!(output("60 mph to km/h").as_deref(), Some("96.5606 km/h"));
        assert_eq!(output("10 m/s to km/h").as_deref(), Some("36 km/h"));
    }

    #[test]
    fn converts_time_units() {
        assert_eq!(output("1 h to min").as_deref(), Some("60 min"));
        assert_eq!(output("2 day to h").as_deref(), Some("48 h"));
        assert_eq!(output("90 s to min").as_deref(), Some("1.5 min"));
        assert_eq!(output("1 day to s").as_deref(), Some("86400 s"));
    }

    #[test]
    fn converts_us_volume_units() {
        assert_eq!(output("1 L to ml").as_deref(), Some("1000 ml"));
        assert_eq!(output("1 gal to L").as_deref(), Some("3.7854 L"));
        assert_eq!(output("3785.411784 ml to gal").as_deref(), Some("1 gal"));
    }

    #[test]
    fn accepts_chinese_units_and_fullwidth_input() {
        assert_eq!(output("１０ 公里 转 英里").as_deref(), Some("6.2137 mi"));
        assert_eq!(output("2 千克 转 磅").as_deref(), Some("4.4092 lb"));
        assert_eq!(output("30 摄氏度 换算成 华氏度").as_deref(), Some("86 °F"));
        assert_eq!(output("2 小时 转 分钟").as_deref(), Some("120 min"));
        assert_eq!(output("1 美制加仑 转 升").as_deref(), Some("3.7854 L"));
    }

    #[test]
    fn accepts_alternate_connectors_and_spacing() {
        assert_eq!(output("10 km -> mi").as_deref(), Some("6.2137 mi"));
        assert_eq!(output("10 km = mi").as_deref(), Some("6.2137 mi"));
        assert_eq!(output("10 km to mi").as_deref(), Some("6.2137 mi"));
        assert_eq!(output("20°C换算华氏").as_deref(), Some("68 °F"));
        assert_eq!(output("10km转mi").as_deref(), Some("6.2137 mi"));
    }

    #[test]
    fn inch_source_is_not_mistaken_for_the_in_connector() {
        assert_eq!(output("10 in to cm").as_deref(), Some("25.4 cm"));
        assert_eq!(output("10 in in cm").as_deref(), Some("25.4 cm"));
        assert_eq!(output("1 min to s").as_deref(), Some("60 s"));
    }

    #[test]
    fn rejects_plain_numbers_text_and_incomplete_conversions() {
        for query in [
            "",
            "42",
            "hello",
            "10 km",
            "100 c",
            "km to mi",
            "10 km to",
            "10 to mi",
            "10 km to seconds",
            "10 km to NaN",
            "NaN m to km",
            "Inf m to km",
            "10 m to km extra",
        ] {
            assert_eq!(convert(query), None, "query should be rejected: {query:?}");
        }
    }

    #[test]
    fn rejects_zero_and_negative_zero() {
        assert_eq!(convert("0 m to km"), None);
        assert_eq!(convert("-0 m to km"), None);
        assert_eq!(convert("0.0 c to f"), None);
    }

    #[test]
    fn rejects_malformed_numbers() {
        for query in [
            "1.2.3 m to cm",
            ". m to cm",
            "1e3 m to km",
            "10,000 m to km",
        ] {
            assert_eq!(convert(query), None, "query should be rejected: {query:?}");
        }
    }

    #[test]
    fn rejects_overlong_and_control_character_inputs() {
        let long = format!("{} m to cm", "1".repeat(MAX_QUERY_CHARS));
        assert_eq!(convert(&long), None);
        assert_eq!(convert("10 m to cm\n"), None);
        assert_eq!(convert("10\0m to cm"), None);
    }

    #[test]
    fn rejects_values_outside_the_bounded_range() {
        assert_eq!(convert("1000000000000000 km to mm"), None);
        assert_eq!(convert("999999999999999999999999 m to km"), None);
    }

    #[test]
    fn formats_with_at_most_four_decimals_and_no_trailing_zeroes() {
        let conversion = convert("10 km to mi").unwrap();
        assert_eq!(conversion.output, "6.2137 mi");
        assert_eq!(conversion.detail, "10 km = 6.2137 mi");
        assert_eq!(conversion.input, "10 km to mi");

        assert_eq!(output("1 m to mm").as_deref(), Some("1000 mm"));
        assert_eq!(output("100 cm to m").as_deref(), Some("1 m"));
        assert_eq!(output("1 m to cm").as_deref(), Some("100 cm"));
        assert!(!output("1 km to mi").unwrap().contains("0000"));
    }

    #[test]
    fn rejects_cross_dimension_conversions() {
        assert_eq!(convert("1 kg to m"), None);
        assert_eq!(convert("1 L to kg"), None);
        assert_eq!(convert("1 hour to km"), None);
        assert_eq!(convert("1 MB to m/s"), None);
        assert_eq!(convert("1 USD to km"), None);
    }

    #[test]
    fn converts_currencies_with_offline_ecb_snapshot() {
        assert_eq!(output("100 USD to CNY").as_deref(), Some("670.3756 CNY"));
        assert_eq!(
            output("100 美元 转 人民币").as_deref(),
            Some("670.3756 CNY")
        );
        assert_eq!(output("100 EUR to JPY").as_deref(), Some("17287 JPY"));
        assert_eq!(output("$100 to ¥").as_deref(), Some("670.3756 CNY"));
        let conversion = convert("100 usd to cny").unwrap();
        assert!(conversion.detail.contains("ECB 参考汇率"));
        assert!(conversion.detail.contains("非实时交易价"));
        assert_eq!(convert("100 USD to XYZ"), None);
    }
}
