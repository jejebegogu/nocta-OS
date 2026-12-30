// Charakterbögen (D-233) einmal ganz durchgeklickt: node tests/system/sheet.js (braucht Playwright). Bilder landen in $SHOTS.
const {chromium}=require('playwright');const path=require('path'),os=require('os'),fs=require('fs');
const R=path.resolve(__dirname,'../..'),DIR=fs.mkdtempSync(path.join(os.tmpdir(),'sheet-')),SHOTS=process.env.SHOTS||DIR;
const assert=require('assert');
(async()=>{const c=await chromium.launchPersistentContext(DIR+'/profil',{viewport:{width:1500,height:950}});const p=await c.newPage();p.setDefaultTimeout(4000);const errs=[];p.on('pageerror',e=>errs.push(e.message));p.on('console',m=>m.type()==='error'&&errs.push(m.text()));
const U='file://'+R+'/system/overlay/usr/share/nocta/sheet/index.html';await p.goto(U);
await p.click('text=New campaign');await p.fill('.dlg input','Strahd');await p.click('.dlg .pri');
const v=q=>p.inputValue(q),T=q=>p.textContent(q),ev=f=>p.evaluate(f);
await p.fill('[data-b=name]','Mira');await p.fill('[data-b=level]','5');await p.fill('[data-b="ab.int.score"]','18');assert.equal(await T('[data-c="mod:int"]'),'+4');
await p.click('[data-a=cast][data-x=int]');assert.equal(await p.getAttribute('[data-b=dc]','placeholder'),'15');
await p.click('[data-a=skill][data-x="Arcana|2"]');assert.equal(await T('[data-c="sk:int:Arcana"]'),'+10');
await p.click('text=Edit table');await p.click('text=Full caster');assert.equal(await T('[data-c="max:3"]'),'2');
// spells
for(const [l,n] of [[3,'Haste'],[1,'Bless']]){await p.click(`[data-x="spells|spell${l}"]`);await p.keyboard.type(n)}
await p.click('[data-b="spells.0.name"]');for(const i of [0,1])await p.click(`[data-x="spells.${i}.conc"]`);
await p.click('[data-tok="spells.0.dmg"]');await p.keyboard.type('8d6+');await p.click('[data-x="spells.0.types"]');await p.keyboard.type('fir');await p.click('#pop .o');await p.keyboard.press('Escape');
const use=async i=>p.locator('[data-a=use]').nth(i).click();
await use(1);const o=await p.locator('#pop .o').allTextContents();assert.deepEqual(o,['Level 32 of 2 left','Without a slotritual, item']);await p.click('#pop .o');assert(await p.isVisible('#conc'));assert.equal(await ev('S().used[3]||S().used[1]'),1);
await use(0);await p.click('#pop .o >> nth=0');assert(await p.isVisible('text=Concentration active. Overwrite?'));await p.screenshot({path:SHOTS+'/d.png'});await p.click('.dlg .pri');
// attack
await p.click('[data-x="atk|atk"]');assert(await p.isVisible('#pop'));await p.fill('#pop input','has');await p.click('#pop .o');assert.equal(await v('[data-b="atk.0.name"]'),'Haste');assert.equal(await p.locator('.ln').count(),2);
await p.click('[data-b="atk.0.name"]');await p.keyboard.type('X');assert(!await p.isVisible('#pop'));
await p.click('[data-tok="atk.0.bonus"]');await p.keyboard.type('6+');await p.click('#pop >> text=Proficiency bonus');await p.click('#pop >> text=Spellcasting modifier');assert.equal(await T('[data-c="tot:atk.0.bonus"]'),'= +13');await p.screenshot({path:SHOTS+'/a.png'});
await p.keyboard.press('Escape');await p.keyboard.press('Control+z');assert.equal(await T('[data-c="tot:atk.0.bonus"]'),'= +9');await p.keyboard.press('Control+Shift+z');
await p.click('[data-x="dis|line"]');await p.keyboard.type('Sunlight');
// hp
await p.fill('[data-b="hp.max"]','40');await p.fill('[data-b="hp.cur"]','40');await p.fill('#dmg','24');await p.click('text=Damage >> nth=1').catch(()=>{});if(await v('[data-b="hp.cur"]')==='40')await p.click('[data-a=hp][data-x="-1"]');assert.equal(await v('[data-b="hp.cur"]'),'16');assert(await p.isVisible('#conc.hit'));await p.screenshot({path:SHOTS+'/h.png'});
// Jedes Feld kann eine Quelle haben, auch in verschobenen Zeilen
const U1='https://www.dandwiki.com/wiki/X_(5e)#:~:text=Earth%20Sense,ground.';
for(const f of ['[data-b="hp.max"]','[data-f="skills.Arcana"]','[data-b="ac.1.v"]','[data-b="race"]']){await p.hover(f);await p.click('#srcb');await p.keyboard.type(U1);await p.click('#pop .o:has-text("Bless")');await p.keyboard.press('Escape');await p.waitForTimeout(300)}
assert.equal(await p.locator('.srcs a').count(),4);assert.equal(await p.locator('.srcs a').first().getAttribute('href'),U1);await p.screenshot({path:SHOTS+'/quelle.png'});
await p.click('[data-x="ac|0"]');assert(await ev('[...document.querySelectorAll(".srcs")].some(b=>b._for.dataset.b==="ac.0.v")'));await p.click('[data-x="ac|0"]');assert.equal(await p.locator('.srcs a').count(),3);assert.equal(await ev('S().links.filter(l=>l.a.startsWith("f:")).length'),3);
await p.locator('.srcs .ln').first().click();await p.waitForTimeout(700);
// Schadensarten: Resistenz halbiert (abgerundet), Nachteil verdoppelt
const cur=()=>v('[data-b="hp.cur"]');await p.fill('[data-b="hp.cur"]','40');
await p.click('[data-x="res|line"]');await p.keyboard.type('fi');await p.waitForTimeout(50);await p.screenshot({path:SHOTS+'/art.png'});await p.click('#pop .o');assert.equal(await v('[data-b="res.0.name"]'),'Fire');
await p.click('[data-x="res|line"]');await p.keyboard.type('Nonmagical');await p.click('[data-x="dis|line"]');await p.keyboard.type('Fire');await p.keyboard.press('Escape');await p.locator('.on3 [title="Ability checks"]').last().click();assert.equal(await ev('S().dis.at(-1).on'),'Ability checks');await p.click('[data-x="vul|line"]');await p.keyboard.type('Cold spells');await p.keyboard.press('Escape');
await p.fill('#dmg','15');await p.click('#dty >> text=Fire');assert.equal(await T('#dprev'),'15 → 7');await p.screenshot({path:SHOTS+'/schaden.png'});await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'33');
await p.fill('#dmg','5');await p.click('#dty >> text=Cold');await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'23');await p.waitForTimeout(2700);await p.click('[data-x="imm|line"]');await p.keyboard.type('poison');await p.keyboard.press('Escape');await p.fill('#dmg','9');await p.click('#dty >> text=Poison');assert.equal(await T('#dprev'),'9 → 0');await p.screenshot({path:SHOTS+'/immun.png'});await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'23');assert(!await p.isVisible('#conc.hit'));
await p.fill('#dmg','3');await p.click('[data-a=dtall]');await p.keyboard.type('acid');await p.keyboard.press('Enter');await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'20');
assert(await p.isVisible('#conc.hit'));await p.fill('#dmg','4');await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'16');await p.click('[data-a=undo]');assert.equal(await cur(),'20');
await p.click('[data-a=fold][data-x="res.0"]');await p.fill('[data-b="res.0.txt"]','Tiefling');await p.fill('[data-b="res.0.link"]','a.b');await p.screenshot({path:SHOTS+'/offen.png'});await p.click('[data-a=fold][data-x="res.0"]');assert(await p.isVisible('a[href="https://a.b"]'));
await p.click('[data-a=hd][data-x=use]');assert.equal(await ev('S().hd.used'),1);await p.click('[data-a=rest][data-x=long]');assert.equal(await ev('S().used.reduce((a,b)=>a+b)'),0);
await p.click('[data-x="clsF|feat"]');await p.keyboard.type('Patreon');await p.click('[data-a=edit]');await p.keyboard.type('a.b');assert.equal(await p.inputValue('[data-b="clsF.0.link"]'),'a.b');await p.fill('[data-b="clsF.0.link"]','');await p.screenshot({path:SHOTS+'/stift.png'});await p.click('[data-a=edit]');await p.locator('[id^=e-]:has([data-b="clsF.0.name"]) [data-a=link]').click();await p.screenshot({path:SHOTS+'/link.png'});await p.keyboard.type('patreon.com/x');const n0=await p.locator('.ln').count();await p.click('#pop .o:has-text("Bless")',{modifiers:['Control']});assert.equal(await p.locator('.ln').count(),n0+1);assert(await p.isVisible('#pop .o.on:has-text("Bless")'));await p.screenshot({path:SHOTS+'/link.png'});await p.click('#pop .o.on');assert.equal(await p.locator('.ln').count(),n0);await p.keyboard.press('Escape');assert.equal(await p.getAttribute('a.nmi','href'),'https://patreon.com/x');
await p.fill('[data-b="clsF.0.txt"]','lang');await p.click('[data-a=fold][data-x="clsF.0"]');assert.equal(await p.locator('[data-b="clsF.0.txt"]').count(),0);assert(await p.isVisible('a.nmi'));await p.screenshot({path:SHOTS+'/zu.png'});await p.click('[data-a=foldall][data-x=clsF]');assert.equal(await p.inputValue('[data-b="clsF.0.txt"]'),'lang');await p.waitForTimeout(150);await p.screenshot({path:SHOTS+'/auf.png'});
await p.click('.toc >> text=1st level');await p.waitForTimeout(900);await p.screenshot({path:SHOTS+'/s2.png'});await p.locator('.ln').last().click();await p.waitForTimeout(800);
// notes
await p.click('.seg >> text=Notes');await p.click('[data-a=newnote]');await p.click('#pop >> text=Markdown');await p.keyboard.type('Barovia');await p.fill('[data-b=text]','# Town\nThe **raven** sits');await p.click('[data-a=tag][data-x=Location]');
const [fc]=await Promise.all([p.waitForEvent('filechooser'),p.click('text=Insert image')]);await fc.setFiles(R+'/system/overlay/usr/share/icons/hicolor/256x256/apps/umbra.png');await p.waitForFunction(()=>document.querySelector('[data-b=text]').value.includes('img:'));await p.waitForTimeout(50);await p.click('text=Read');assert(await p.isVisible('.mdv img'));
await p.click('[data-a=newnote]');await p.click('#pop >> text=Character sheet');await p.keyboard.type('Borin');await p.fill('#nq','raven');assert.equal(await p.locator('.nit').count(),1);await p.click('.nit');await p.screenshot({path:SHOTS+'/n.png'});
await p.waitForTimeout(500);await p.reload();const [f2]=await Promise.all([p.waitForEvent('filechooser'),p.click('[data-a=cover]')]);await f2.setFiles(R+'/system/overlay/usr/share/icons/hicolor/256x256/apps/umbra.png');await p.waitForTimeout(900);await p.screenshot({path:SHOTS+'/c.png'});
await p.click('.cv');assert.equal(await v('[data-b=name]'),'Mira');assert.equal(await ev('C.notes.length'),2);
// Kette offen: ein echter Mausklick auf einen Eintrag im Bogen verlinkt ihn, öffnet weder Website noch Eintrag; dann eigenes Menü statt Browser-Menü
await p.click('[data-x="raceF|feat"]');await p.keyboard.type('Tremorsight');await p.click('.seg >> text=Sheet');
await ev('S().raceF.at(-1).link="https://a.b";S().raceF.at(-1).open=false;render()');const R0='#e-'+await ev('S().raceF.at(-1).id'),nl=()=>ev('S().links.length'),l0=await nl();
const at2=async(q,o)=>{await p.locator(q).first().scrollIntoViewIfNeeded();const b=await p.locator(q).first().boundingBox();await p.mouse.move(b.x+b.width/2,b.y+b.height/2,{steps:12});await p.mouse.down(o);await p.waitForTimeout(60);await p.mouse.up(o)};
await p.hover('[data-b="race"]');await at2('#srcb');await p.screenshot({path:SHOTS+'/kette.png'});await p.keyboard.down('Control');await at2(R0);await p.keyboard.up('Control');
assert.equal(await nl(),l0+1);assert(await p.isVisible('#pop'));assert(await p.isVisible(R0+'.lkd'));assert.equal(await ev('S().raceF.at(-1).open'),false);
await at2(R0+' a[href]');assert.equal(await nl(),l0);assert.equal(await p.locator('#pop,.lk').count(),0);await p.hover('[data-b="race"]');await at2('#srcb');assert.equal(c.pages().length,2);
await p.mouse.wheel(0,200);await p.waitForTimeout(150);assert(await p.isVisible('#pop'));await p.keyboard.press('Escape');assert.equal(await p.locator('.lk,#pop').count(),0);
await p.hover('[data-b="race"]');await at2('#srcb');await at2('header h1');assert.equal(await p.locator('.lk,#pop').count(),0);assert.equal(await nl(),l0);
await ev('addEventListener("contextmenu",e=>window.cm=e.defaultPrevented)');await p.click('h1',{button:'right'});assert.equal(await ev('cm'),true);assert.equal(await p.locator('#pop').count(),0);
await p.click('[data-b="name"]',{button:'right'});assert(await p.isVisible('#pop.menu >> text=Paste'));await p.screenshot({path:SHOTS+'/menue.png'});await p.click('#pop >> text=Select all');await p.keyboard.type('Mira');assert.equal(await v('[data-b=name]'),'Mira');
// Senses: ziehen, über die Kette einfügen, Menü an der Zahl, altes Textfeld übernehmen
await ev('S().raceF.at(-1).txt="60 feet";S().raceF.at(-1).link="";render()');
const drag=async(from,dy)=>{await p.locator(from).first().scrollIntoViewIfNeeded();const a=await p.locator(from).first().boundingBox(),b=await p.locator('#s-senses').boundingBox();await p.mouse.move(a.x+a.width/2,a.y+a.height/2);await p.mouse.down();await p.mouse.move(b.x+60,b.y+20,{steps:15});await p.screenshot({path:SHOTS+'/ziehen.png'});await p.mouse.up();await p.waitForTimeout(150)};
const se=f=>ev('JSON.stringify(S().senses.map(e=>'+f+'))');
await drag(R0+' .nmi');assert.equal(await se('[e.name,e.txt]'),'[["Tremorsight","60 feet"]]');assert.equal(await nl(),l0+1);assert(await p.isVisible('[data-b="senses.0.txt"]'));await p.waitForTimeout(300);await p.screenshot({path:SHOTS+'/senses.png'});
await drag(R0+' .nmi');assert.equal(await se('1'),'[1]');
await p.click(R0+' .ln',{button:'right'});await p.screenshot({path:SHOTS+'/zahl.png'});await p.click('#pop >> text=Remove all its links');assert.equal(await nl(),l0);await p.click('[data-a=rm][data-x="senses|0"]');
await p.fill('[data-b=subrace]','Deep');await p.evaluate(()=>scr().scrollTop=0);await p.click('[data-a=ins]');await p.waitForTimeout(300);await p.screenshot({path:SHOTS+'/einf.png'});await at2(R0);await p.keyboard.press('Escape');assert.equal(await se('e.name'),'["Tremorsight"]');
await ev('S().senses[0].txt="";render()');await p.click('[id^=e-]:has([data-b="senses.0.name"]) .ln',{button:'right'});await p.click('#pop >> text=/Insert .Tremorsight. here/');assert.equal(await se('e.txt'),'["60 feet"]');
assert.equal(await ev('(()=>{const c=newCamp("x"),s=c.sheet;s.senses="";s.raceF=[{id:"q",name:"Trem",txt:"T"}];s.links=[{n:1,a:"f:senses",b:"q"}];full(c);return s.senses.length+s.senses[0].name+s.senses[0].txt+(s.links[0].a===s.senses[0].id)})()'),'1TremTtrue');
assert.equal(await ev('(()=>{const c=newCamp("x"),s=c.sheet;s.senses="Darkvision 60 ft\\nBlind";s.src={senses:"a.b"};full(c);return s.senses.length+s.senses[0].txt+s.senses[0].link})()'),'1Darkvision 60 ft\nBlinda.b');
// Vulnerability verdoppelt, auch doppelt eingetragen nur einmal; Disadvantage zählt nur für Würfe
assert.deepEqual(await ev('(()=>{const k=JSON.stringify([S().vul,S().dis,S().res]),r=[];S().res=[];S().dis=[];ui.dt="Lightning";S().vul=[{id:"v",name:"Lightning"}];r.push(taken(9));S().dis=[{id:"d",name:"Lightning"}];S().vul.push({id:"w",name:"Lightning"});r.push(taken(9));S().res=[{id:"r",name:"Lightning"},{id:"q",name:"Lightning"}];r.push(taken(15));ui.dmg="15";r.push(dprev());ui.dmg="";S().vul=[];r.push(taken(9));[S().vul,S().dis,S().res]=JSON.parse(k);ui.dt="";return r})()'),[18,18,14,'15 → 7 → 14',4]);
// Laufschrift: zu langer Text läuft bis zum Ende und zurück, beim Bearbeiten steht er
const IM='[data-b="imm.0.name"]',im=await v(IM),sl=()=>p.locator(IM).evaluate(e=>[e.scrollLeft,e.scrollWidth-e.clientWidth]);
await ev('S().imm[0].name="Nonmagical bludgeoning, piercing";render()');await p.waitForFunction(q=>{const e=document.querySelector(q);return e.scrollLeft>5},IM);await p.waitForFunction(q=>{const e=document.querySelector(q),d=e.scrollWidth-e.clientWidth;if(e.scrollLeft>=d-1)window.end=1;return window.end&&e.scrollLeft<d-5},IM,{timeout:15000});
await p.click(IM);await p.keyboard.press('Home');await p.waitForTimeout(100);const s0=(await sl())[0];await p.waitForTimeout(1800);assert.equal((await sl())[0],s0);await p.keyboard.press('Escape');await ev('document.activeElement.blur();S().imm[0].name='+JSON.stringify(im)+';render()');
// Hit dice pro Level: Max rechnet mit, von Hand geht vor
await p.fill('[data-b="hd.die"]','1d10');assert.equal(await p.getAttribute('[data-b="hd.max"]','placeholder'),await v('[data-b=level]'));await ev('window.HU=S().hd.used;S().hd.used=lvl();render()');await p.click('[data-a=hd][data-x=use]');assert.equal(await ev('S().hd.used===lvl()'),true);await p.fill('[data-b="hd.max"]','99');await p.click('[data-a=hd][data-x=use]');assert.equal(await ev('S().hd.used===lvl()+1'),true);
await ev('S().hd={die:"",max:"",used:HU};render()');
// Alignment: Raster zum Anklicken, eigener Text geht auch
const AL='[data-b="det.Alignment"]';await p.click('[data-a=align]');assert.equal(await p.locator('#pop .o').count(),10);await p.waitForTimeout(300);await p.screenshot({path:SHOTS+'/alignment.png'});await p.click('#pop [data-v="Chaotic Good"]');assert.equal(await v(AL),'Chaotic Good');assert.equal(await p.locator('#pop').count(),0);
await p.click('[data-a=align]');assert(await p.isVisible('#pop .on[data-v="Chaotic Good"]'));await p.fill(AL,'Mostly hungry');await p.keyboard.press('Escape');assert.equal(await ev('S().det.Alignment'),'Mostly hungry');
// Eine Nummer je Quelle: Acid und Fire türkis 2, Igneous Origin blau 2; wird Fire selbst angehängt, bekommt es dazu eine neue blaue Nummer
const L0=await ev('JSON.stringify(S().links)');
assert.equal(await ev('(()=>{const c=newCamp("x"),s=c.sheet;delete s.linkV;s.raceF=[{id:"t",name:"T"},{id:"i",name:"I"}];s.res=[{id:"a",name:"Acid"},{id:"f",name:"Fire"}];s.links=[{n:1,a:"f:race",b:"t"},{n:2,a:"a",b:"i"},{n:3,a:"i",b:"f"}];full(c);full(c);return s.links.map(l=>l.n+l.a+">"+l.b).join()})()'),'1f:race>t,2a>i,2f>i');
await ev('S().links=[];S().res=[{id:"ac",name:"Acid",txt:"",link:""},{id:"fi",name:"Fire",txt:"",link:""}];S().raceF.push({id:"ig",name:"Igneous Origin",txt:"",link:"",open:false});render();scr().scrollTop=0');
for(const id of ['ac','fi']){await p.click('#e-'+id+' [data-a=link]');await at2('#e-ig');await p.keyboard.press('Escape');await p.waitForTimeout(300)}
await p.click("[data-x=\"vul|line\"]");await p.keyboard.type("Cold");await p.keyboard.press("Escape");await p.hover('[data-b=race]');await at2('#srcb');await at2('#e-fi');await p.keyboard.press('Escape');await p.waitForTimeout(300);
const num=id=>ev(`[...document.querySelectorAll('#e-${id} .ln')].map(b=>(b.matches('.src')?'blau':'')+b.textContent).join()`);
assert.deepEqual([await num('ig'),await num('ac'),await num('fi'),await T('.srcs .ln:not(.src)')],['blau1','1','blau2,1','2']);await p.screenshot({path:SHOTS+'/nummern.png'});
await p.click('#e-ig .ln.src');assert.deepEqual(await p.locator('#pop .o').allTextContents(),['Acid','Fire']);await p.keyboard.press('Escape');
await p.click('#e-ac .ln',{button:'right'});await p.click('#pop >> text=Make this one the source');assert.equal(await num('ac'),'blau3');
// Auch ein festes Feld kann Quelle sein: per Klick im Bogen und über die Suche
await ev('S().links=[];render();scr().scrollTop=0');await p.hover('[data-b=race]');await at2('#srcb');await p.screenshot({path:SHOTS+'/felder.png'});await p.keyboard.down('Control');await at2('[data-b=level]');await p.keyboard.up('Control');assert.equal(await ev('S().links.map(l=>l.a+">"+l.b).join()'),'f:race>f:level');assert(await p.isVisible('.srcs .ln.src'));
await p.fill('#pop input:not([data-web])','arcana');await p.click('#pop .o >> text=Arcana');assert.equal(await p.locator('#pop,.lk').count(),0);assert.equal(await ev('S().links[1].b+S().links[1].n'),'f:skills.Arcana2');await p.keyboard.press('Escape');await p.waitForTimeout(300);
assert.deepEqual(await ev('fieldSrc().filter(x=>!x.n||/undefined|[.]/.test(x.n)&&x.n!=="Max. spells prepared").map(x=>x.e.id)'),[]);assert.equal(await ev("new Set(fieldSrc().map(x=>x.n)).size===fieldSrc().length"),true);
// Slots per level: Überschrift, Zeile und einzelne Zahl nehmen Quellen an und sind selbst welche
await ev('window.UT=ui.table;ui.table=true;S().links=[];render()');for(const f of ['table','table.10']){await p.hover(`[data-f="${f}"]`,{force:true});await at2('#srcb');await p.locator('#pop input:not([data-web])').fill('Tremorsight');await p.click('#pop .o');await p.keyboard.press('Escape');await p.waitForTimeout(300)}
await p.hover('[data-b="table.10.5"]');await at2('#srcb');await p.keyboard.type('a.b/c');await at2('[data-f="table.3"]');await p.keyboard.press('Escape');await p.waitForTimeout(400);await p.locator('[data-f="table"]').scrollIntoViewIfNeeded();await p.screenshot({path:SHOTS+'/tabelle.png'});
assert.equal(await ev('S().links.map(l=>l.n+l.a).join()+S().links[2].b+S().src["table.10.5"]'),'1f:table,1f:table.10,2f:table.10.5f:table.3a.b/c');await ev('ui.table=false;render();A.jump(null,"f:table.10.5")');assert(await p.isVisible('[data-b="table.10.5"]'));await ev('ui.table=UT;delete S().src["table.10.5"]');
await ev('S().links='+L0+';S().raceF.pop();render()');
await ev('ch(s=>{for(const l of ["raceF","senses"])dropNode(s,s[l].pop().id)})');
// Spell-Angaben: Vorschläge, eigener Text, V S M; alte Spells ohne die Felder gehen auch
await ev('window.SP=JSON.stringify(S().spells);S().spells=[{id:"g",name:"Guidance",open:true,bonus:[],dmg:[],types:[],txt:"",conc:true,prep:false,lvl:1}];full(C);render()');
await p.click('[data-b="spells.0.time"]');await p.click('#pop >> text="1 bonus action"');assert.equal(await v('[data-b="spells.0.time"]'),'1 bonus action');await p.fill('[data-b="spells.0.range"]','13 feet');await p.keyboard.press('Escape');
await p.click('[data-x="spells.0.cv"]');await p.click('[data-x="spells.0.cm"]');await p.fill('[data-b="spells.0.mat"]','a leaf');await p.fill('[data-b="spells.0.dur"]','up to 1 min');await p.waitForTimeout(250);await p.screenshot({path:SHOTS+'/spell.png'});await p.click('#pop .o');
// Saving throw: Art wählen, die DC kommt von selbst; eine verlinkte Attacke übernimmt beides
await p.keyboard.press('Escape');await p.click('[data-x="spells.0.roll|save"]');await p.click('[data-x="spells.0.sv|str"]');const DC=await ev('dc()');assert.equal(await T('[data-c="tot:spells.0.bonus"]'),'= DC '+DC);await p.screenshot({path:SHOTS+'/save.png'});
await ev('window.AK=JSON.stringify([S().atk,S().links])');await p.click('[data-x="atk|atk"]');await p.click('#pop .o >> text=Guidance');assert.equal(await ev('hit("atk."+(S().atk.length-1))'),`STR save, DC ${DC}`);await ev('[S().atk,S().links]=JSON.parse(AK);S().spells[0].roll="atk";render()');assert.equal(await ev('hit("spells.0")'),await ev('sg(satk())+" to hit"'));await ev('S().spells[0].roll="save";render()');
assert.equal(await ev('(()=>{const c=newCamp("x");c.sheet.spells=[{id:"o",bonus:[{k:"dc"}],types:[],dmg:[]},{id:"p",bonus:[],types:[],dmg:[]}];full(c);return c.sheet.spells.map(e=>e.roll).join()})()'),'save,');
assert.match(await ev('pdfHtml().replace(/<[^>]+>/g,"")'),/1 bonus action · 13 feet · V, M \(a leaf\) · Concentration, up to 1 minute · STR save, DC/);await p.click('[data-a=fold][data-x="spells.0"]');assert(await p.isVisible('text=/STR save, DC .* 1 bonus action · 13 feet · V, M \\(a leaf\\) · up to 1 minute/'));await p.screenshot({path:SHOTS+'/spell2.png'});await ev('S().spells=JSON.parse(SP);render()');
// Schaden pro Level: „1d10 lvl1“ und Enter, die höchste erreichte Stufe zählt, Festes immer
await ev('window.CT=JSON.stringify([S().cantrips,S().level]);S().level="4";S().cantrips=[{id:"ps",name:"Primal Savagery",open:true,bonus:[],dmg:[],types:[],txt:""}];full(C);render()');
await p.click('[data-tok="cantrips.0.dmg"]');for(const x of ['1d10 lvl1','2d10 level 5','3d10@11','2']){await p.keyboard.type(x);await p.keyboard.press('Enter')}await p.keyboard.press('Escape');
const DM='[data-c="tot:cantrips.0.dmg"]',pale=()=>p.locator('[data-f="cantrips.0.dmg"] .chip.off').count();assert.equal(await T(DM),'= 1d10 + 2');assert.equal(await pale(),2);await p.fill('[data-b=level]','12');assert.equal(await T(DM),'= 3d10 + 2');assert.equal(await pale(),2);await p.fill('[data-b=level]','5');assert.equal(await T(DM),'= 2d10 + 2');
assert.deepEqual(await ev('["1d10 LVL 5","d6 lv3","4 lvl2","lvl5","1d10","12"].map(x=>JSON.stringify(parseTok(x)))'),['{"k":"dice","v":"1d10","l":5}','{"k":"dice","v":"1d6","l":3}','{"k":"flat","v":"4","l":2}','null','{"k":"dice","v":"1d10"}','{"k":"flat","v":"12"}']);await p.locator(DM).scrollIntoViewIfNeeded();await p.screenshot({path:SHOTS+'/stufen.png'});await ev('[S().cantrips,S().level]=JSON.parse(CT);render()');
// PDF: jeder Sprung hat ein Ziel, Websites sind Links, kein Skript aus Texten; ohne den Helfer kommt der Druckdialog
const H=await ev(`(()=>{ch(s=>{s.raceF.push({id:'pq',name:'Long <img src=x onerror=alert(1)>',txt:'word '.repeat(60),link:'a.b'});s.links.push({n:nextLn(s,'pq'),a:'f:race',b:'pq'})});const h=pdfHtml();A.undo();return h})()`);
const pp=await c.newPage();await pp.setContent(H);const pd=await pp.evaluate(()=>{const a=[...document.querySelectorAll('a[href^="#"]')];return{n:a.length,tot:a.filter(x=>!document.getElementById(x.getAttribute('href').slice(1))).map(x=>x.outerHTML),web:document.querySelectorAll('a[href="https://a.b"]').length,img:document.querySelectorAll('img[src=x]').length,ids:new Set([...document.querySelectorAll('[id]')].map(e=>e.id)).size===document.querySelectorAll('[id]').length}});
assert(pd.n>5);assert.deepEqual([pd.tot,pd.img,pd.ids],[[],0,true]);assert(pd.web>=2);await pp.close();
const [d]=await Promise.all([p.waitForEvent('download'),p.click('text=Export .dnd')]);await d.saveAs(DIR+'/kampagne.dnd');await p.click('text=‹ Campaigns');const [f3]=await Promise.all([p.waitForEvent('filechooser'),p.click('text=Open .dnd')]);await f3.setFiles(DIR+'/kampagne.dnd');await p.waitForSelector('text=is already here');await p.click('.dlg .pri');await p.waitForTimeout(400);await p.click('text=‹ Campaigns');assert.equal(await p.locator('.camp').count(),1);
await p.click('.cv');await p.waitForTimeout(300);await p.screenshot({path:SHOTS+'/s1.png'});
assert.deepEqual(errs,[]);console.log('OK');await c.close()})().catch(e=>{console.error(e);process.exit(1)});
