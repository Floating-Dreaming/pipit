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
    let (value, remainder) = parse_number_prefix(&normalized)?;
    if !value.is_finite() || value == 0.0 || value.abs() > MAX_ABS_VALUE {
        return None;
    }

    let (source, target) = split_conversion(remainder)?;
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
    let detail = format!("{value_text} {} = {output}", source.display());

    Some(Conversion {
        input: input.to_owned(),
        output,
        detail,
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
        _ => return None,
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
    }
}
