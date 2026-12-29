// LegacySync's icon, three choices (R940, kit 22): A the two machines, B the
// round arrows its PC window has, C the X51v inside the arrows (the first
// draft in icon_drafts_1_programs.js, with the real X51v). The X51v is
// LegacySync's own drawing (pc/legacysync/src/window/page.html, measured on
// the photo) without its lettering: no one's name in an icon. `X51V_SCREEN`:
// a picture of the OS for its display (a data: address), else a sunset like
// the default wallpaper.
const X51V_SHOWS = typeof X51V_SCREEN === 'undefined' ? '' : X51V_SCREEN;
// Its corner at x, y, `w` wide (1.67 times as high).
const x51v = (p, x, y, w) => {
  const out = 'M8 0H292Q300 1 300 9V420C300 458 284 487 244 494Q200 501 150 501T56 494C16 487 0 458 0 420V9Q0 1 8 0Z';
  const btn = [56, 94.5, 204, 243.7].map(b => `<circle cx="${b}" cy="441" r="14" fill="#000"/><circle cx="${b}" cy="441" r="12.5" fill="url(#${p}-bt)"/>`).join('');
  return `<defs>
${lin(p + '-al', [[0, '#8d9290'], [.02, '#f4f6f3'], [.07, '#b9bdb9'], [.5, '#d6d9d5'], [.93, '#b9bdb9'], [.98, '#eceeeb'], [1, '#878c89']], 1, 0)}
${lin(p + '-bk', [[0, '#2c3034'], [.05, '#0f1012'], [1, '#050506']])}
${lin(p + '-bt', [[0, '#ffffff'], [.55, '#c4c8c5'], [1, '#8f9592']])}
${lin(p + '-sky', [[0, '#5a3b8c'], [.45, '#e0603a'], [.7, '#ffc24a'], [1, '#2a1420']])}
${lin(p + '-gl', [[0, '#fff', .42], [1, '#fff', .04]], 1, 1)}</defs>
<g transform="translate(${x} ${y}) scale(${w / 300})">
<path d="${out}" fill="url(#${p}-al)" stroke="#2a2e31" stroke-width="5" filter="url(#fx-paper)"/>
<path d="M27.5 3H272.5V420C272.5 455 262 471 232 474C214 476 196 475 186 481Q170 488 150 488T114 481C104 475 86 476 68 474C38 471 27.5 455 27.5 420Z" fill="url(#${p}-bk)"/>
<circle cx="150" cy="30" r="12" fill="#c9f27a" stroke="#7fc21a" stroke-width="5"/>
<rect x="33" y="60" width="234" height="322" fill="url(#${p}-sky)"/>
${X51V_SHOWS && `<image href="${X51V_SHOWS}" x="33" y="60" width="234" height="322" preserveAspectRatio="none"/>`}
<path d="M33 60H267V150L33 290Z" fill="url(#${p}-gl)"/>
${btn}<ellipse cx="150" cy="454" rx="35" ry="30" fill="#000"/><ellipse cx="150" cy="454" rx="32" ry="26" fill="url(#${p}-bt)"/>
</g>`;
};
// A flat wide screen on its stand, lit: the app's PC (sync_mockups.rs `pc`).
const wide = (p, x, y, w, h) => `<defs>
${lin(p + '-fr', [[0, '#fbfcfd'], [.5, '#b4bcc6'], [1, '#666f7b']])}${lin(p + '-in', [[0, '#3a4048'], [1, '#0f1216']])}
${lin(p + '-sc', [[0, '#bfe6ff'], [.45, '#4fa5ee'], [1, '#0f4aa6']])}${lin(p + '-gs', [[0, '#fff', .6], [1, '#fff', .08]])}
${lin(p + '-nk', [[0, '#5b6470'], [.5, '#dfe5ea'], [1, '#6b7480']], 1, 0)}</defs>
<path d="M${x + w * .42} ${y + h - 2} h${w * .16} l3 24 h${-w * .16 - 6} Z" fill="url(#${p}-nk)"/>
<ellipse cx="${x + w / 2}" cy="${y + h + 25}" rx="${w * .25}" ry="8" fill="url(#${p}-fr)" stroke="#4c5664" stroke-width="1.5" filter="url(#fx-small)"/>
<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="11" fill="url(#${p}-fr)" stroke="#3c4450" stroke-width="2" filter="url(#fx-glass)"/>
<rect x="${x + 5}" y="${y + 5}" width="${w - 10}" height="${h - 10}" rx="7" fill="url(#${p}-in)"/>
<rect x="${x + 11}" y="${y + 11}" width="${w - 22}" height="${h - 22}" rx="2" fill="url(#${p}-sc)"/>
<path d="M${x + 11} ${y + 11} H${x + w * .74} L${x + w * .4} ${y + h - 11} H${x + 11} Z" fill="url(#${p}-gs)"/>`;

ICONS['LegacySync A'] = `${shadow(128, 226, 112, 13, 'lsa-sh')}
${wide('lsa', 8, 24, 206, 142)}
<ellipse cx="190" cy="236" rx="52" ry="8" fill="#000" opacity=".4" filter="url(#fx-blur1)"/>
${x51v('lsap', 142, 66, 100)}`;

ICONS['LegacySync B'] = `${shadow(128, 236, 92, 12, 'lsb-sh')}<defs>
${lin('lsb-g', [[0, '#cdf7c4'], [.49, '#4cbf47'], [.5, '#148a26'], [1, '#49c24f']])}${lin('lsb-w', [[0, '#ffffff'], [1, '#f1fbf1']])}</defs>
<circle cx="128" cy="124" r="108" fill="url(#lsb-g)" stroke="#0b5a18" stroke-width="3" filter="url(#fx-glass)"/>
<circle cx="128" cy="124" r="103" fill="none" stroke="#fff" stroke-opacity=".6" stroke-width="4"/>
<g transform="translate(8 4) scale(5)" filter="url(#fx-small)"><g fill="none" stroke="url(#lsb-w)" stroke-width="5.2"><path d="M12.4 21A12 12 0 0 1 33.2 16.3"/><path d="M35.6 27A12 12 0 0 1 14.8 31.7"/></g><g fill="url(#lsb-w)"><path d="M38.4 22.5L39.2 11.3 27.4 21.2Z"/><path d="M9.6 25.5L8.8 36.7 20.6 26.8Z"/></g></g>
<path d="M30 108 a98 96 0 0 1 196 0 Q128 142 30 108Z" fill="#fff" opacity=".22"/>`;

// An arrow round the middle: from `a0` to `a1` degrees (clockwise), its head
// at `a1`, `w` thick.
const roundArrow = (r, a0, a1, w, fill, dark) => {
  const at = (rad, a) => [128 + rad * Math.cos(a * Math.PI / 180), 126 + rad * Math.sin(a * Math.PI / 180)].map(v => v.toFixed(1)).join(' ');
  const o = r + w / 2, i = r - w / 2, h = w * .62;
  return `<path d="M${at(o, a0)} A${o} ${o} 0 0 1 ${at(o, a1)} L${at(o + h, a1)} L${at(r, a1 + 27)} L${at(i - h, a1)} L${at(i, a1)} A${i} ${i} 0 0 0 ${at(i, a0)} Z" fill="${fill}" stroke="${dark}" stroke-width="2.5" stroke-linejoin="round" filter="url(#fx-glass)"/>`;
};
// (the pick, 2026-12-26: B)
ICONS.LegacySync = ICONS['LegacySync B'];
ICONS['LegacySync C'] = `${shadow(128, 240, 88, 11, 'lsc-sh')}<defs>
${lin('lsc-g', [[0, '#d6fab8'], [.5, '#36b02a'], [1, '#126810']])}${lin('lsc-b', [[0, '#c6ecff'], [.5, '#2a7fe0'], [1, '#0b3a80']])}</defs>
${roundArrow(96, 190, 322, 27, 'url(#lsc-g)', '#0c4a0b')}
${roundArrow(96, 10, 142, 27, 'url(#lsc-b)', '#08285c')}
${x51v('lscp', 80, 46, 96)}`;
