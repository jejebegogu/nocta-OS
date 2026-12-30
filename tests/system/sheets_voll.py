#!/usr/bin/env python3
"""Baut eine .dnd, die alles benutzt, was die HTML-Fassung kann. Aufruf: sheets_voll.py ziel.dnd"""
import base64, io, json, sys
from PIL import Image, ImageDraw

def pic(a, b, w=640, h=400, fmt="WEBP"):
    im = Image.new("RGB", (w, h), a); d = ImageDraw.Draw(im); d.ellipse((w * .3, h * .2, w * .7, h * .8), fill=b)
    o = io.BytesIO(); im.save(o, fmt, quality=85); return f"data:image/{fmt.lower()};base64," + base64.b64encode(o.getvalue()).decode()

d = lambda v, **k: dict(k="dice", v=v, **k)
fl = lambda v, **k: dict(k="flat", v=v, **k)
WEB = "https://www.dandwiki.com/wiki/Dwarf_(5e)#:~:text=Dwarven%20Resilience"
def line(i, name, **k): return dict(id=i, name=name, link="", txt="", open=False, **k) if "txt" not in k else dict(dict(id=i, name=name, link="", open=False), **k)
def feat(i, name, txt="", link="", **k): return dict(id=i, name=name, txt=txt, link=link, **k)
def spell(i, name, lvl, **k):
    e = dict(id=i, name=name, open=False, bonus=[], dmg=[], types=[], txt="", conc=False, prep=False, time="", range="", cv=False, cs=False, cm=False, mat="", dur="", roll="", sv="", fx=[], lvl=lvl); e.update(k); return e
LANG = "Born under the third bridge of Baldur’s Gate, raised by an owl & a very tired monk.\n\n" + "She never learned to whistle, but she learned to listen. " * 14
table = {str(l): ["", str(min(4, l + 1))] + (["3"] if l > 3 else []) + (["2"] if l > 4 else []) for l in range(1, 21)}
def sheet(**k):
    s = dict(name="Mira Ä. O’Neill", cls="Wizard / Barbarian", level="5", prof="", ab={a: dict(score=v, save=a in ("int", "wis")) for a, v in dict(str="8", dex=14, con="13", int="18", wis="12", cha="10").items()},
        skills={"Arcana": 2, "History": 1, "Perception": 1, "Sleight of Hand": 1}, castAb="int", speed="25", initM="+2", passive="", ac=[dict(id="ac1", n="Unarmored", v="12"), dict(id="ac2", n="Mage armor", v="15")],
        senses=[feat("se1", "Darkvision", "60 feet, shades of gray.", WEB), feat("se2", "Tremorsight", "", open=False)], race="Dwarf", subrace="Duergar",
        res=[line("re1", "Poison", link=WEB) if False else dict(id="re1", name="Poison", link=WEB, txt="Dwarven Resilience", open=True), dict(id="re2", name="Fire", link="", txt="", open=False, cond=dict(id="sp3", name="Absorb Elements"), up=False), dict(id="re3", name="Nonmagical bludgeoning, piercing, slashing", link="", txt="", open=False, cond=dict(id="", name=""), up=True)],
        vul=[dict(id="vu1", name="Fire", link="", txt="", open=False)], imm=[dict(id="im1", name="Psychic", link="", txt="", open=False)],
        adv=[dict(id="ad1", name="Poison", link="", txt="", open=False, on="Saving throws"), dict(id="ad2", name="Strength", link="", txt="", open=False, on="Both", cond=dict(id="cf1", name="Rage"), up=False)], dis=[dict(id="di1", name="Sunlight: attacks and sight-based Perception", link="", txt="", open=False, on="Ability checks")],
        raceF=[feat("rf1", "Dwarven Resilience", "You have advantage on saving throws against poison.", WEB), feat("rf2", "Stonecunning", "Twice your proficiency bonus.", open=False)], subF=[feat("sf1", "Duergar Magic", "Enlarge/Reduce once per long rest.", act="a")],
        clsF=[dict(feat("cf1", "Rage", "Bonus damage while raging.", act="b"), fol=dict(k="b", name="Rage strike", dmg=[d("1d6"), fl("2")], types=["Slashing"], up=True, l="", fresh=False)), feat("cf2", "Arcane Recovery", LANG)],
        hp=dict(cur="31", max="38", temp="5"), ds=dict(s=1, f=2), hd=dict(die="1d6", max="", used=2),
        atk=[dict(id="at1", name="Fire Bolt", open=True, roll="atk", sv="", bonus=[dict(k="satk")], dmg=[d("1d10", l=1), d("2d10", l=5), d("3d10", l=11)], types=["Fire"], fx=[], txt="120 ft", act="a"), dict(id="at2", name="Gust", open=False, roll="save", sv="str", bonus=[dict(k="dc")], dmg=[], types=[], fx=[dict(n="Push", d="5", w="fail"), dict(n="Prone", d="", w="fail"), dict(n="Half damage", d="", w="success")], txt="", act="b"),
             dict(id="at3", name="Handaxe", open=True, roll="atk", sv="", bonus=[dict(k="ab", v="str"), dict(k="prof"), fl("1")], dmg=[d("1d6"), dict(k="ab", v="str"), fl("1")], types=["Slashing"], fx=[], txt="")],
        otherAtk="Unarmed strike: 1 bludgeoning", pTool="Smith’s tools", pWeapon="Daggers, axes", pArmor="none", rest=dict(short="Arcane Recovery", long="Everything", slots="both"), money=dict(pp="1", gp="215", ep="", sp="14", cp="3"),
        appearance="Copper braid, one ear shorter.", backstory=LANG, portrait="portraitA1", det=dict(Background="Sage", Alignment="Chaotic Good", Eyes="Grey", Hair="Copper", Skin="Ash", Age="61", Weight="140 lb", Height="4'3\""), feat="War Caster", lang="Common, Dwarvish, Undercommon", traits="Counts stairs.", bonds="The owl.", ideals="Knowledge", flaws="Touches levers.", allies="Harpers",
        carry="120", tw="64", tworth="900 gp", magic=[dict(id="mi1", name="Wand of Secrets", txt="3 charges", amount="", worth="500", weight="1", att=True, link=WEB)], potions=[dict(id="po1", name="Potion of Healing", txt="2d4+2", amount="3", worth="50", weight="", att=False, act="b")], valuables="Opal ring", comps=[dict(id="co1", name="Diamond", txt="", amount="2", worth="300", weight="0", att=False)], tools=[dict(id="to1", name="Rope, 50 ft", txt="", amount="", worth="1", weight="10", att=False)], poss="A jar of teeth",
        cantrips=[spell("ca1", "Fire Bolt", 0, time="1 action", range="120 feet", cv=True, cs=True, dur="Instantaneous", roll="atk", dmg=[d("1d10", l=1), d("2d10", l=5)], types=["Fire"])],
        spells=[spell("sp1", "Heat Metal", 2, time="1 action", range="60 feet", cv=True, cs=True, cm=True, mat="a piece of iron and a flame", dur="up to 1 minute", conc=True, prep=True, dmg=[d("2d8"), d("1d8", per=True)], types=["Fire"], fol=dict(k="b", name="", dmg=[], types=[], up=True, l="3", fresh=False), txt="Metal glows red-hot."),
                spell("sp2", "Fireball", 3, open=True, prep=True, time="1 action", range="150 feet", cv=True, cs=True, cm=True, mat="bat guano & sulfur", dur="Instantaneous", roll="save", sv="dex", bonus=[dict(k="dc")], dmg=[d("8d6"), d("1d6", per=True)], types=["Fire"], fx=[dict(n="Half damage", d="", w="success")]),
                spell("sp3", "Absorb Elements", 1, time="1 reaction", dur="1 round", cs=True, prep=True), spell("sp4", "Wish", 9)],
        resources=[dict(id="rs1", name="Rage", max="3", used=1)], table=table, used=[0, 2, 1, 0, 0, 0, 0, 0, 0, 0], dc="", satk="", maxPrep="9",
        creatures=[dict(id="cr1", type="Familiar", name="Hoot", species="Owl", AC="11", HP="1", Fly="60", DEX="13", Skills="Perception +3", Traits="Flyby"), dict(id="cr2", type="Wild shape", name="", species="Badger")],
        conc=dict(id="sp1", name="Heat Metal"), linkV=2, turn=dict(a=1, b=0, r=0, ax=1, bx=0, rx=0),
        links=[dict(n=1, a="at1", b="ca1"), dict(n=2, a="ad1", b="rf1"), dict(n=2, a="re1", b="rf1"), dict(n=2, a="f:hp.max", b="rf1"), dict(n=3, a="f:skills.Arcana", b="f:cls"), dict(n=4, a="f:table.3.2", b="cf2"), dict(n=5, a="f:at1.dmg", b="f:level"), dict(n=6, a="f:ac2.v", b="mi1")],
        src={"hp.max": WEB, "skills.Arcana": "example.org/arcana", "table.5.3": WEB, "cf1.txt": WEB})
    s.update(k); return s
mate = sheet(name="Brakk", cls="Fighter", level="3", links=[], src={}, conc=None, portrait="", spells=[], creatures=[], backstory="Knows the moonstone vault.")
notes = [dict(id="no1", type="md", title="Session 1 – Ankunft", tags=["Session", "Location", "Höhle"], text="# Barovia\nWe met **Ismark** and *Ireena*.\n\n- mist\n- wolves\n1. run\n\n> Beware the moonstone.\n\n![map](img:mapB2)\n\n[wiki](https://example.org/x) and `code` ~~gone~~\n---\n```\nHP 12\n```\n![lost](img:nope)"),
         dict(id="no2", type="sheet", tags=["NPC"], sheet=mate), dict(id="no3", type="md", title="", tags=[], text="empty title")]
camp = dict(id="vollcamp1", name="Curse of Strahd", cover="coverC3", bg="bgD4", created=1798000000000, changed=1798500000000, sheet=sheet(), notes=notes)
out = dict(format="nocta-sheets", version=1, campaign=camp, images=dict(portraitA1=pic("#345", "#c84", 400, 560), mapB2=pic("#264", "#dda", 1200, 700), coverC3=pic("#622", "#fc6", fmt="PNG"), bgD4=pic("#123a4a", "#7a4a2a", 1920, 1080, "JPEG")))
json.dump(out, open(sys.argv[1], "w"), ensure_ascii=False)
