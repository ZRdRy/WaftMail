import Foundation

/// Characters written by name or number in HTML, like `&amp;` and `&#8217;`.
nonisolated enum HTMLEntities {
    static func decode(_ text: String) -> String {
        guard text.utf8.contains(UInt8(ascii: "&")) else { return text }
        let source = Array(text.unicodeScalars)
        var out = String.UnicodeScalarView()
        var at = 0
        while at < source.count {
            if source[at] == "&", let (decoded, length) = entity(in: source, at: at + 1) {
                out.append(contentsOf: decoded.unicodeScalars)
                at += 1 + length
            } else {
                out.append(source[at])
                at += 1
            }
        }
        return String(out)
    }

    /// The entity after an `&`, and how many characters it takes up.
    private static func entity(in source: [Unicode.Scalar], at start: Int) -> (String, Int)? {
        guard start < source.count else { return nil }
        if source[start] == "#" { return numbered(in: source, at: start + 1) }
        var end = start
        while end < source.count, end - start < 32, source[end].isASCII, source[end].properties.isAlphabetic || (48...57).contains(source[end].value) {
            end += 1
        }
        guard end > start else { return nil }
        let name = String(String.UnicodeScalarView(source[start..<end]))
        if end < source.count, source[end] == ";" { return named[name].map { ($0, end - start + 1) } }
        // The oldest names also count without a semicolon.
        for length in stride(from: min(name.count, 6), through: 2, by: -1) {
            let short = String(name.prefix(length))
            if withoutSemicolon.contains(short), let character = named[short] { return (character, length) }
        }
        return nil
    }

    private static func numbered(in source: [Unicode.Scalar], at start: Int) -> (String, Int)? {
        var end = start
        var radix: UInt32 = 10
        if end < source.count, source[end] == "x" || source[end] == "X" {
            radix = 16
            end += 1
        }
        let digits = end
        var value: UInt32 = 0
        while end < source.count, source[end].isASCII, let digit = Character(source[end]).hexDigitValue, digit < radix {
            value = min(value * radix + UInt32(digit), 0x110000)
            end += 1
        }
        guard end > digits else { return nil }
        if end < source.count, source[end] == ";" { end += 1 }
        let scalar = windows[value].flatMap { Unicode.Scalar($0) } ?? (value == 0 ? nil : Unicode.Scalar(value)) ?? "\u{fffd}"
        return (String(Character(scalar)), end - start + 1)
    }

    /// Numbers old Windows programs use for characters that live elsewhere.
    private static let windows: [UInt32: UInt32] = [
        0x80: 0x20ac, 0x82: 0x201a, 0x83: 0x192, 0x84: 0x201e, 0x85: 0x2026, 0x86: 0x2020, 0x87: 0x2021, 0x88: 0x2c6, 0x89: 0x2030,
        0x8a: 0x160, 0x8b: 0x2039, 0x8c: 0x152, 0x8e: 0x17d, 0x91: 0x2018, 0x92: 0x2019, 0x93: 0x201c, 0x94: 0x201d, 0x95: 0x2022,
        0x96: 0x2013, 0x97: 0x2014, 0x98: 0x2dc, 0x99: 0x2122, 0x9a: 0x161, 0x9b: 0x203a, 0x9c: 0x153, 0x9e: 0x17e, 0x9f: 0x178,
    ]

    private static let withoutSemicolon: Set<String> = Set(named.keys.filter { name in
        ["amp", "AMP", "lt", "LT", "gt", "GT", "quot", "QUOT", "COPY", "REG"].contains(name)
            || named[name]?.unicodeScalars.first.map { (0xa0...0xff).contains($0.value) } == true
    })

    private static let named: [String: String] = {
        var names: [String: String] = [:]
        for entry in table.split(whereSeparator: \.isWhitespace) {
            let parts = entry.split(separator: ":")
            guard parts.count == 2, let scalar = UInt32(parts[1], radix: 16).flatMap(Unicode.Scalar.init) else { continue }
            names[String(parts[0])] = String(Character(scalar))
        }
        return names
    }()

    /// Name and character number of each entity.
    private static let table = """
        Tab:9 NewLine:a excl:21 QUOT:22 quot:22 num:23 dollar:24 percnt:25 AMP:26 amp:26 apos:27 lpar:28 rpar:29 ast:2a plus:2b comma:2c period:2e \
        sol:2f colon:3a semi:3b LT:3c lt:3c equals:3d GT:3e gt:3e quest:3f commat:40 lbrack:5b bsol:5c rbrack:5d Hat:5e lowbar:5f grave:60 \
        lbrace:7b vert:7c rbrace:7d nbsp:a0 iexcl:a1 cent:a2 pound:a3 curren:a4 yen:a5 brvbar:a6 sect:a7 uml:a8 COPY:a9 copy:a9 ordf:aa laquo:ab \
        not:ac shy:ad REG:ae reg:ae macr:af deg:b0 plusmn:b1 sup2:b2 sup3:b3 acute:b4 micro:b5 para:b6 middot:b7 cedil:b8 sup1:b9 ordm:ba raquo:bb \
        frac14:bc frac12:bd frac34:be iquest:bf Agrave:c0 Aacute:c1 Acirc:c2 Atilde:c3 Auml:c4 Aring:c5 AElig:c6 Ccedil:c7 Egrave:c8 Eacute:c9 \
        Ecirc:ca Euml:cb Igrave:cc Iacute:cd Icirc:ce Iuml:cf ETH:d0 Ntilde:d1 Ograve:d2 Oacute:d3 Ocirc:d4 Otilde:d5 Ouml:d6 times:d7 Oslash:d8 \
        Ugrave:d9 Uacute:da Ucirc:db Uuml:dc Yacute:dd THORN:de szlig:df agrave:e0 aacute:e1 acirc:e2 atilde:e3 auml:e4 aring:e5 aelig:e6 \
        ccedil:e7 egrave:e8 eacute:e9 ecirc:ea euml:eb igrave:ec iacute:ed icirc:ee iuml:ef eth:f0 ntilde:f1 ograve:f2 oacute:f3 ocirc:f4 \
        otilde:f5 ouml:f6 divide:f7 oslash:f8 ugrave:f9 uacute:fa ucirc:fb uuml:fc yacute:fd thorn:fe yuml:ff OElig:152 oelig:153 Scaron:160 \
        scaron:161 Yuml:178 fnof:192 circ:2c6 tilde:2dc Alpha:391 Beta:392 Gamma:393 Delta:394 Epsilon:395 Zeta:396 Eta:397 Theta:398 Iota:399 \
        Kappa:39a Lambda:39b Mu:39c Nu:39d Xi:39e Omicron:39f Pi:3a0 Rho:3a1 Sigma:3a3 Tau:3a4 Upsilon:3a5 Phi:3a6 Chi:3a7 Psi:3a8 Omega:3a9 \
        alpha:3b1 beta:3b2 gamma:3b3 delta:3b4 epsilon:3b5 zeta:3b6 eta:3b7 theta:3b8 iota:3b9 kappa:3ba lambda:3bb mu:3bc nu:3bd xi:3be \
        omicron:3bf pi:3c0 rho:3c1 sigmaf:3c2 sigma:3c3 tau:3c4 upsilon:3c5 phi:3c6 chi:3c7 psi:3c8 omega:3c9 thetasym:3d1 upsih:3d2 piv:3d6 \
        ensp:2002 emsp:2003 thinsp:2009 ZeroWidthSpace:200b zwnj:200c zwj:200d lrm:200e rlm:200f dash:2010 hyphen:2010 ndash:2013 mdash:2014 \
        lsquo:2018 rsquo:2019 sbquo:201a ldquo:201c rdquo:201d bdquo:201e dagger:2020 Dagger:2021 bull:2022 hellip:2026 permil:2030 prime:2032 \
        Prime:2033 lsaquo:2039 rsaquo:203a oline:203e frasl:2044 NoBreak:2060 euro:20ac image:2111 weierp:2118 real:211c trade:2122 alefsym:2135 \
        larr:2190 uarr:2191 rarr:2192 darr:2193 harr:2194 crarr:21b5 lArr:21d0 uArr:21d1 rArr:21d2 dArr:21d3 hArr:21d4 forall:2200 part:2202 \
        exist:2203 empty:2205 nabla:2207 isin:2208 notin:2209 ni:220b prod:220f sum:2211 minus:2212 lowast:2217 radic:221a prop:221d infin:221e \
        ang:2220 and:2227 or:2228 cap:2229 cup:222a int:222b there4:2234 sim:223c cong:2245 asymp:2248 ne:2260 equiv:2261 le:2264 ge:2265 sub:2282 \
        sup:2283 nsub:2284 sube:2286 supe:2287 oplus:2295 otimes:2297 perp:22a5 sdot:22c5 lceil:2308 rceil:2309 lfloor:230a rfloor:230b lang:2329 \
        rang:232a loz:25ca starf:2605 star:2606 phone:260e spades:2660 clubs:2663 hearts:2665 diams:2666 check:2713
        """
}
