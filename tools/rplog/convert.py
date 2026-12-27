"""os-slim F10: RunLog lines as rp_log! records.

Usage: python tools/rplog/convert.py <repo root> <file>...
(e.g. `python tools/rplog/convert.py . shell/today/src/image/radios.rs`)

`write!(RunLog, ...)` -> `rp_log!(RunLog, ...)`, `writeln!(RunLog, ...)` ->
`rp_logln!(RunLog, ...)`, whitespace and newlines after the paren kept;
the format must be a string literal (else left alone, and said). The
macros come from the crate root's `#[macro_use] extern crate rp_log_macro`.
"""
import re
import sys

root = sys.argv[1]
PAT = re.compile(r'\b(write|writeln)!\((\s*)((?:rp_hal_x51v::devices::)?RunLog)(\s*),(\s*)(r#*)?"')
total = 0
for rel in sys.argv[2:]:
    p = f'{root}/{rel}'
    s = open(p, encoding='utf-8').read()
    n = [0, 0]

    def sub(m):
        ln = m.group(1) == 'writeln'
        n[ln] += 1
        mac = 'rp_logln' if ln else 'rp_log'
        return f'{mac}!({m.group(2)}{m.group(3)}{m.group(4)},{m.group(5)}{m.group(6) or ""}"'

    s2 = PAT.sub(sub, s)
    left = len(re.findall(r'\b(?:write|writeln)!\(\s*(?:rp_hal_x51v::devices::)?RunLog\s*,', s2))
    if s2 == s:
        continue
    open(p, 'w', encoding='utf-8', newline='\n').write(s2)
    total += n[0] + n[1]
    print(f'{rel}: {n[0]} rp_log, {n[1]} rp_logln, {left} left (format not a literal)')
print('total', total)
