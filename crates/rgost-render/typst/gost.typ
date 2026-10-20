// rgost: шаблон оформления текстовых документов по ГОСТ Р 2.105-2019.
//
// Параметры приходят из профиля rgost (`profile`) и метаданных документа
// (`meta`); номера разделов, таблиц и т. п. уже посчитаны в rgost и
// передаются готовыми строками.
//
// Основные надписи — по ГОСТ Р 2.104-2023 (формы 2 и 2а), лист регистрации
// изменений — по форме 3 ГОСТ Р 2.503-2023.

// Толщины линий рамки и таблиц. Не `thin`/`thick`: так в математике Typst
// называются пробелы, и `$a \, b$` вывел бы длину текстом.
#let line-thin = 0.25mm
#let line-thick = 0.5mm

// Профиль доступен вспомогательным функциям через состояние.
#let cfg = state("rgost-profile", none)

#let or-empty(value) = if value == none { [] } else { value }
// Текст графы: без выравнивания по ширине и абзацного отступа основного
// текста — иначе многострочное наименование растягивается по графе.
#let field(body, size: 9pt) = {
  set par(justify: false, first-line-indent: 0mm)
  text(size: size, hyphenate: false, body)
}
#let change-headers = ([Изм.], [Лист], [№ докум.], [Подп.], [Дата])

// Основные надписи и дополнительные графы — по ГОСТ Р 2.104-2023,
// приложение Б (формы 2 и 2а). Линии — основные и тонкие (п. 5.2).

// Вертикальные и горизонтальные линии сетки: основная или тонкая.
#let vl(x, start: 0, end: none, w: line-thick) = grid.vline(x: x, start: start, end: end, stroke: w)
#let hl(y, start: 0, end: none, w: line-thin) = grid.hline(y: y, start: start, end: end, stroke: w)

// Графа подписи: роль, фамилия, подпись, дата (графы 10–13).
#let roles(meta) = {
  let s = meta.signatures
  (
    ([Разраб.], s.at("developer", default: none)),
    ([Пров.], s.at("checker", default: none)),
    // Третья строка в форме свободная; заполняется, если задан tech_control.
    (if "tech_control" in s [Т. контр.], s.at("tech_control", default: none)),
    ([Н. контр.], s.at("norm_control", default: none)),
    ([Утв.], s.at("approver", default: none)),
  )
}

// Форма 2 — первый (заглавный) лист, 185 × 40 мм.
#let form2(meta, sheet, sheets) = {
  let c = grid.cell
  grid(
    //        7    10    23    15    10    70    5    5    5   15    10    10
    columns: (7mm, 10mm, 23mm, 15mm, 10mm, 70mm, 5mm, 5mm, 5mm, 15mm, 10mm, 10mm),
    rows: (5mm,) * 8,
    stroke: none,
    align: center + horizon,
    inset: 0.5mm,
    // Левая часть: графы изменений (14–18) и подписей (10–13).
    ..range(1, 6).map(x => vl(x, end: 3)),
    ..range(2, 6).map(x => vl(x, start: 3)),
    hl(1, end: 5), hl(2, end: 5),
    hl(3, w: line-thick),
    ..range(4, 8).map(y => hl(y, end: 5)),
    ..change-headers.enumerate().map(((i, t)) => c(x: i, y: 2, field(size: 7pt, t))),
    ..roles(meta)
      .enumerate()
      .map(((i, (role, name))) => (
        c(x: 0, y: 3 + i, colspan: 2, align: left + horizon, field(size: 7pt, role)),
        c(x: 2, y: 3 + i, align: left + horizon, field(size: 7pt, or-empty(name))),
      ))
      .flatten(),
    // Графа 2 — обозначение; графа 35 — версия.
    c(x: 5, y: 0, colspan: 6, rowspan: 3, field(size: 14pt, or-empty(meta.designation))),
    vl(11, end: 3, w: line-thin),
    hl(1, start: 11),
    c(x: 11, y: 0, field(size: 6pt)[Вер.]),
    c(x: 11, y: 1, rowspan: 2, field(or-empty(meta.version))),
    // Графа 1 — наименование.
    vl(6, start: 3),
    c(x: 5, y: 3, rowspan: 5, field(size: 11pt, {
      or-empty(meta.title)
      if meta.subtitle != none {
        linebreak()
        meta.subtitle
      }
    })),
    // Графы 4, 7, 8 — литера, лист, листов.
    vl(7, start: 4, end: 5, w: line-thin),
    vl(8, start: 4, end: 5, w: line-thin),
    vl(9, start: 3, end: 5),
    vl(10, start: 3, end: 5),
    hl(4, start: 6),
    hl(5, start: 6, w: line-thick),
    c(x: 6, y: 3, colspan: 3, field(size: 7pt)[Лит.]),
    c(x: 9, y: 3, field(size: 7pt)[Лист]),
    c(x: 10, y: 3, colspan: 2, field(size: 7pt)[Листов]),
    c(x: 6, y: 4, field(or-empty(meta.litera))),
    c(x: 9, y: 4, field(str(sheet))),
    c(x: 10, y: 4, colspan: 2, field(str(sheets))),
    // Графа 9 — организация.
    c(x: 6, y: 5, colspan: 6, rowspan: 3, field(size: 10pt, or-empty(meta.organization))),
  )
}

// Форма 2а — последующие листы, 185 × 15 мм.
#let form2a(meta, sheet) = {
  let c = grid.cell
  grid(
    columns: (7mm, 10mm, 23mm, 15mm, 10mm, 100mm, 10mm, 10mm),
    rows: (5mm,) * 3,
    stroke: none,
    align: center + horizon,
    inset: 0.5mm,
    ..range(1, 8).map(x => vl(x)),
    hl(1, end: 5), hl(2, end: 5),
    hl(1, start: 6),
    ..change-headers.enumerate().map(((i, t)) => c(x: i, y: 2, field(size: 7pt, t))),
    c(x: 5, y: 0, rowspan: 3, field(size: 14pt, or-empty(meta.designation))),
    c(x: 6, y: 0, field(size: 6pt)[Вер.]),
    c(x: 6, y: 1, rowspan: 2, field(or-empty(meta.version))),
    c(x: 7, y: 0, field(size: 7pt)[Лист]),
    c(x: 7, y: 1, rowspan: 2, field(str(sheet))),
  )
}

// Дополнительная графа на поле подшивки: подпись повёрнута, читается снизу вверх.
#let side-graphs(items) = grid(
  columns: (5mm, 7mm),
  rows: items.map(((_, h)) => h),
  stroke: line-thick,
  align: center + horizon,
  ..items.map(((label, _)) => (rotate(-90deg, reflow: true, field(size: 6.5pt, label)), [])).flatten(),
)

// Графы 19–23 (каждый лист) и 24–25 (первый лист) на поле подшивки.
#let margin-graphs(p, first-sheet) = {
  let f = p.frame
  let x = f.left - 12mm
  // Графы 19–23 прижаты к нижней линии рамки: 145 мм.
  place(top + left, dx: x, dy: p.page.height - f.bottom - 145mm, side-graphs((
    ([Подп. и дата], 35mm),
    ([Инв. № дубл.], 25mm),
    ([Взам. инв. №], 25mm),
    ([Подп. и дата], 35mm),
    ([Инв. № подл.], 25mm),
  )))
  // Графы 25 и 24 прижаты к верхней линии рамки: 120 мм.
  if first-sheet {
    place(top + left, dx: x, dy: f.top, side-graphs((
      ([Перв. примен.], 60mm),
      ([Справ. №], 60mm),
    )))
  }
}

// Рамка, основная надпись и дополнительные графы на листах начиная с `first`.
#let frame-layer(p, meta, first) = context {
  let pg = here().page()
  let items = {
    // Титульный лист — без рамки, но с графами 19–23 (п. 8.9, поле 9).
    if pg < first {
      margin-graphs(p, false)
    }
    if pg >= first {
      let f = p.frame
      place(top + left, dx: f.left, dy: f.top, rect(
        width: p.page.width - f.left - f.right,
        height: p.page.height - f.top - f.bottom,
        stroke: line-thick,
      ))
      let sheet = counter(page).get().first()
      let stamp = if pg == first {
        form2(meta, sheet, counter(page).final().first())
      } else {
        form2a(meta, sheet)
      }
      place(bottom + right, dx: -f.right, dy: -f.bottom, box(stroke: line-thick, stamp))
      margin-graphs(p, pg == first)
      // Графы 31 и 32 — под рамкой.
      place(bottom + right, dx: -f.right, dy: -0.8mm, box(width: 185mm, {
        set text(size: 7pt)
        grid(columns: (135mm, 50mm), align(right)[Копировал#h(10mm)], align(center)[Формат А4])
      }))
    }
  }
  if page.flipped {
    // Альбомный лист — это книжный, повёрнутый для чтения по часовой стрелке:
    // рамка и основная надпись те же, поле подшивки сверху, надпись слева внизу.
    place(top + left, dx: p.page.height, rotate(90deg, origin: top + left,
      box(width: p.page.width, height: p.page.height, items)))
  } else {
    items
  }
}

// Блок подписи на титульном листе.
#let sign-block(head, name, year, position: none) = block(width: 80mm, {
  set align(left)
  upper(head)
  v(4mm)
  if position != none {
    position
    v(2mm)
  }
  box(width: 35mm, height: 0.8em, stroke: (bottom: line-thin))
  h(2mm)
  name
  v(4mm)
  [«#box(width: 8mm, height: 0.8em, stroke: (bottom: line-thin))» ]
  box(width: 30mm, height: 0.8em, stroke: (bottom: line-thin))
  [ #year г.]
})

// Титульный лист (раздел 8 стандарта, упрощённо). Подписи из основной
// надписи на титульном листе не повторяют (п. 8.9, поле 8): с рамкой гриф
// «Утверждаю» берётся из `title_approver`, «Разработал» не выводится.
#let make-title-page(meta, year, frame) = {
  set par(first-line-indent: 0mm, justify: false)
  let s = meta.signatures
  let approver = if "title_approver" in s { s.title_approver } else if not frame and "approver" in s { s.approver }
  grid(
    columns: (1fr, 1fr),
    column-gutter: 10mm,
    align(left, if "agreed" in s { sign-block([Согласовано], s.agreed, year, position: s.at("agreed_position", default: none)) }),
    align(right, if approver != none { sign-block([Утверждаю], approver, year, position: s.at("title_approver_position", default: none)) }),
  )
  v(1fr)
  align(center, {
    if meta.organization != none {
      text(size: 12pt, meta.organization)
      v(15mm)
    }
    text(size: 16pt, weight: "bold", upper(or-empty(meta.title)))
    if meta.subtitle != none {
      v(6mm)
      text(size: 14pt, meta.subtitle)
    }
    if meta.designation != none {
      v(6mm)
      text(size: 14pt, meta.designation)
    }
  })
  v(1fr)
  if not frame and "developer" in s {
    align(right, sign-block([Разработал], s.developer, year))
  }
  v(1fr)
  align(center, str(year))
}

// Главная функция шаблона: `#show: gost.with(...)`.
#let gost(profile: none, meta: none, frame: true, title-page: true, year: none, body) = {
  let p = profile
  let first = if title-page { 2 } else { 1 }

  set document(title: meta.title)
  set text(
    font: "PT Astra Serif",
    size: p.font.body_size,
    lang: "ru",
    hyphenate: true,
    top-edge: "ascender",
    bottom-edge: "descender",
  )
  set par(
    justify: true,
    leading: p.text.leading,
    spacing: p.text.leading,
    first-line-indent: (amount: p.text.paragraph_indent, all: true),
  )
  set page(
    width: p.page.width,
    height: p.page.height,
    margin: if frame {
      (
        left: p.frame.left + p.text.inset_horizontal,
        right: p.frame.right + p.text.inset_horizontal,
        top: p.frame.top + p.text.inset_vertical,
        // форма 2а — 15 мм; на первом листе ещё 25 мм резервирует заглушка ниже
        bottom: p.frame.bottom + 15mm + p.text.inset_vertical,
      )
    } else { p.frameless },
    // Сноски нумеруются заново на каждой странице (п. 6.13.5).
    header: counter(footnote).update(0),
    background: if frame { frame-layer(p, meta, first) },
    footer: if not frame {
      context if here().page() >= first { align(center, counter(page).display()) }
    },
  )
  set footnote(numbering: "1)")
  set footnote.entry(indent: p.text.paragraph_indent)
  show footnote.entry: set text(size: p.font.small_size)

  show heading: it => {
    // Заголовки без номера («Содержание» и т. п.) — по центру.
    if it.has("label") and it.label == <rgost-centered> {
      return block(width: 100%, above: p.headings.spacing, below: p.headings.spacing, sticky: true, align(
        center,
        text(size: p.font.section_heading_size, weight: "bold", hyphenate: false, it.body),
      ))
    }
    let size = if it.level == 1 {
      p.font.section_heading_size
    } else if it.level == 2 {
      p.font.subsection_heading_size
    } else {
      p.font.body_size
    }
    block(above: p.headings.spacing, below: p.headings.spacing, sticky: true, par(
      first-line-indent: (amount: p.text.paragraph_indent, all: true),
      justify: false,
      text(size: size, weight: "bold", hyphenate: false, it.body),
    ))
  }

  cfg.update(p)
  if title-page {
    make-title-page(meta, year, frame)
    pagebreak()
  }
  if frame {
    // Место под форму 2 (40 мм вместо 15 мм формы 2а) на первом листе с рамкой.
    place(bottom, float: true, clearance: 0mm, block(width: 100%, height: 25mm))
  }
  body
}

// Альбомные листы (п. 6.8.6): страница повёрнута, поля — от повёрнутой рамки
// (их считает генератор). Рамку и надпись поворачивает `frame-layer`.
#let landscape(margin: auto, body) = page(flipped: true, margin: margin, body)

// Раздел, подраздел, пункт. `body` уже содержит номер.
#let section(level: 1, new-page: false, body) = {
  if new-page { pagebreak(weak: true) }
  heading(level: level, body)
}

// Заголовок без номера, по центру: «Содержание», «Лист регистрации изменений».
#let unnumbered(new-page: false, outlined: true, body) = {
  if new-page { pagebreak(weak: true) }
  [#heading(level: 1, outlined: outlined, body) <rgost-centered>]
}

// Содержание.
#let toc(new-page: false, title) = {
  unnumbered(new-page: new-page, outlined: false, title)
  set par(first-line-indent: 0mm)
  outline(title: none, indent: auto)
}

// Лист регистрации изменений (п. 5.1.8) по форме 3 ГОСТ Р 2.503-2023.
// Размеры граф в стандарте не заданы (примечание 2 к форме) — пропорции с рисунка.
#let change-log(new-page: false, rows: 24, title) = {
  if new-page { pagebreak(weak: true) }
  // Заголовок формы — внутри таблицы; невидимый заголовок нужен содержанию и закладкам.
  place(hide(heading(level: 1, title)))
  set par(first-line-indent: 0mm, justify: false)
  let head(body) = align(center + horizon, text(size: 8pt, hyphenate: true, body))
  table(
    columns: (52fr, 73fr, 72fr, 61fr, 81fr, 92fr, 89fr, 145fr, 83fr, 53fr),
    rows: (8mm, auto, auto) + (8mm,) * rows,
    stroke: line-thin,
    table.header(
      table.cell(colspan: 10, head(text(size: 10pt, title))),
      table.cell(rowspan: 2, head[Изм.]),
      table.cell(colspan: 4, head[Номера листов (страниц)]),
      table.cell(rowspan: 2, head[Всего листов (страниц) в документе]),
      table.cell(rowspan: 2, head[Номер документа]),
      table.cell(rowspan: 2, head[Входящий номер сопроводительного документа и дата]),
      table.cell(rowspan: 2, head[Подпись]),
      table.cell(rowspan: 2, head[Дата]),
      head[изменённых],
      head[заменённых],
      head[новых],
      head[аннулированных],
    ),
    ..range(rows * 10).map(_ => []),
  )
}

// Приложение (п. 6.3.4): с новой страницы, обозначение и статус по центру.
#let appendix(designation, status, title) = context {
  let p = cfg.get()
  pagebreak(weak: true)
  // Невидимый заголовок — для содержания и закладок PDF.
  place(hide(heading(level: 1, [Приложение #designation #title])))
  set par(first-line-indent: 0mm, justify: false)
  align(center, text(size: p.font.section_heading_size, weight: "bold")[Приложение #designation])
  if status != none { align(center)[(#status)] }
  v(p.headings.spacing / 2)
  align(center, text(size: p.font.section_heading_size, weight: "bold", hyphenate: false, title))
  v(p.headings.spacing / 2)
}

// Элемент перечисления (п. 6.7.2): с абзацного отступа, вложенные — глубже.
#let item(marker, depth: 0, body) = context {
  let indent = cfg.get().text.paragraph_indent
  set par(first-line-indent: 0mm)
  [#h(indent * (depth + 1))#marker #body]
}

// Таблица (п. 6.8): «Таблица N — Наименование» слева над таблицей,
// головка отделена двойной линией и повторяется на каждой странице,
// над перенесёнными частями — «Продолжение таблицы N» (п. 6.8.7).
#let gost-table(number: none, caption: none, columns: 1, header: (), rows: ()) = context {
  let p = cfg.get()
  let start = here().page()
  // «Таблица» — разреженным шрифтом (п. 6.8.2, Изм. № 2).
  block(sticky: true, par(first-line-indent: 0mm, justify: false, {
    [#text(tracking: 0.25em)[Таблица] #number]
    if caption != none [ — #caption]
  }))
  set text(size: p.font.small_size)
  set par(first-line-indent: 0mm, justify: false)
  let pad-y = 2.2mm
  block(below: 1.2em, table(
    columns: (1fr,) * columns,
    inset: (x: 1.5mm, y: pad-y),
    stroke: line-thin,
    // Значения — по центру графы и строки (п. 6.8.22); боковик — слева.
    align: (x, _) => if x == 0 and columns > 1 { left + horizon } else { center + horizon },
    table.header(
      // Первая строка головки видна только на перенесённых частях.
      table.cell(colspan: columns, stroke: none, inset: 0mm, align: left, context {
        if here().page() > start {
          block(inset: (bottom: 1.5mm), text(size: p.font.body_size)[Продолжение таблицы #number])
        }
      }),
      ..header.map(h => align(center, h)),
      // Узкая пустая строка между двумя линиями — двойная линия под головкой.
      table.cell(colspan: columns, inset: 0mm, block(height: 0.6mm)),
    ),
    ..rows.flatten(),
  ))
}

// Рисунок (п. 6.9): по центру; подрисуночный текст, затем «Рисунок N —
// Наименование» (п. 6.9.4).
#let gost-figure(number: none, caption: none, explanation: none, body) = block(width: 100%, breakable: false, {
  set par(first-line-indent: 0mm, justify: false)
  align(center, body)
  v(2mm)
  if explanation != none {
    block(width: 100%, {
      set par(justify: true)
      explanation
    })
    v(1mm)
  }
  align(center, {
    [Рисунок #number]
    if caption != none [ — #caption]
  })
})

// Рисунок шириной `width`, но не выше свободного места на листе: высокая
// схема уменьшается с сохранением пропорций. 20 мм оставлены под подпись.
#let fit-image(path, width) = layout(size => {
  let img = image(path, width: width)
  let room = size.height - 20mm
  if measure(img, width: size.width).height > room {
    image(path, height: room)
  } else {
    img
  }
})

#let missing-image(path) = rect(
  width: 75%,
  height: 40mm,
  stroke: (paint: red, thickness: line-thin, dash: "dashed"),
  align(center + horizon, text(fill: red)[нет файла: #raw(path)]),
)

// Формула (п. 6.10): по центру, номер в скобках у правого края.
#let gost-formula(number: none, body) = block(width: 100%, grid(
  columns: (1fr, auto, 1fr),
  align: (left, center + horizon, right + horizon),
  [], body, if number != none [(#number)],
))

// Пояснения к формуле: «где» без абзацного отступа.
#let gost-where(body) = {
  set par(first-line-indent: 0mm)
  body
}

// Примечание (п. 6.12): «Примечание — …» или «Примечания» и нумерованный список.
#let note(..items) = context {
  set text(size: cfg.get().font.small_size)
  let word(w) = text(tracking: 0.25em, w)
  let items = items.pos()
  if items.len() == 1 {
    par[#word[Примечание] — #items.first()]
  } else {
    par(word[Примечания])
    for (i, it) in items.enumerate() {
      par[#(i + 1) #it]
    }
  }
}

#let code(lang: none, src) = context {
  set text(size: cfg.get().font.small_size)
  raw(block: true, lang: lang, src)
}

#let unresolved(label) = text(fill: red, [??#label])
