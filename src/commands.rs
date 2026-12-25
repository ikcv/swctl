use super::Res;
const MAX_COMMANDS: usize = 64;
const MAX_LEN: usize = 4096;

fn push(list: &mut Vec<String>, text: &str) -> Res<()> {
    let s = text.trim();
    if s.is_empty() {
        return Ok(());
    }
    if list.len() >= MAX_COMMANDS {
        return Err("每批最多 64 条命令".into());
    }
    if s.len() > MAX_LEN || s.chars().any(char::is_control) {
        return Err("命令过长或含控制字符".into());
    }
    list.push(s.to_owned());
    Ok(())
}

// Shells remove outer quotes. Multiple multi-word arguments retain their boundaries.
pub fn parse(args: &[String]) -> Res<Vec<String>> {
    let split_args = args.len() > 1 && args.iter().all(|s| s.split_whitespace().nth(1).is_some());
    let input = if split_args {
        args.join("\n")
    } else {
        args.join(" ")
    };
    let input = input
        .trim_start_matches('\u{feff}')
        .replace(['\t', '\u{a0}', '\u{3000}'], " ");
    let mut list = Vec::new();
    for line in input.lines() {
        let mut quote = None;
        let mut start = 0;
        let mut escaped = false;
        for (i, ch) in line.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
                continue;
            }
            if let Some(q) = quote {
                if ch == q {
                    quote = None
                }
            } else if ch == '"' || ch == '\'' {
                quote = Some(ch);
            } else if ch == ';' || ch == '；' {
                push(&mut list, &line[start..i])?;
                start = i + ch.len_utf8();
            }
        }
        if quote.is_some() {
            return Err("命令中的引号未闭合".into());
        }
        push(&mut list, &line[start..])?;
    }
    if list.is_empty() {
        return Err("请提供交换机命令，运行 swctl --help 查看示例".into());
    }
    Ok(list)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn parse_args(a: &[&str]) -> Res<Vec<String>> {
        parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }
    #[test]
    fn styles() {
        for argv in [
            vec!["show ip int", "show vlan"],
            vec!["show ip int\u{a0}\n\nshow vlan"],
            vec!["show ip int; show vlan;"],
            vec!["show ip int；show vlan"],
            vec!["\u{feff}show ip int\r\nshow vlan\r\n"],
            vec!["show", "ip", "int", ";", "show", "vlan"],
        ] {
            assert_eq!(parse_args(&argv).unwrap(), ["show ip int", "show vlan"]);
        }
    }
    #[test]
    fn preserves_arguments() {
        assert_eq!(parse_args(&["show", "ip", "int"]).unwrap(), ["show ip int"]);
        assert_eq!(
            parse_args(&["show vlan name 'a;b';show ip ssh"]).unwrap(),
            ["show vlan name 'a;b'", "show ip ssh"]
        );
    }
    #[test]
    fn invalid_input() {
        for s in [" \n;;", "show\u{1b}", "show ip \"", "show x\rshow y"] {
            assert!(parse_args(&[s]).is_err())
        }
        assert!(parse_args(&[&"show vlan;".repeat(65)]).is_err());
        assert!(parse_args(&[&"x".repeat(4097)]).is_err())
    }
}
