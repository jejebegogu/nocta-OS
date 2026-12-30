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
for(const f of ['[data-b="hp.max"]','[data-f="skills.Arcana"]','[data-b="ac.1.v"]','[data-b="senses"]']){await p.hover(f);await p.click('#srcb');await p.keyboard.type(U1);await p.click('#pop .o:has-text("Bless")');await p.keyboard.press('Escape');await p.waitForTimeout(300)}
assert.equal(await p.locator('.srcs a').count(),4);assert.equal(await p.locator('.srcs a').first().getAttribute('href'),U1);await p.screenshot({path:SHOTS+'/quelle.png'});
await p.click('[data-x="ac|0"]');assert(await ev('[...document.querySelectorAll(".srcs")].some(b=>b._for.dataset.b==="ac.0.v")'));await p.click('[data-x="ac|0"]');assert.equal(await p.locator('.srcs a').count(),3);assert.equal(await ev('S().links.filter(l=>l.a.startsWith("f:")).length'),3);
await p.locator('.srcs .ln').first().click();await p.waitForTimeout(700);
// Schadensarten: Resistenz halbiert (abgerundet), Nachteil verdoppelt
const cur=()=>v('[data-b="hp.cur"]');await p.fill('[data-b="hp.cur"]','40');
await p.click('[data-x="res|line"]');await p.keyboard.type('fi');await p.waitForTimeout(50);await p.screenshot({path:SHOTS+'/art.png'});await p.click('#pop .o');assert.equal(await v('[data-b="res.0.name"]'),'Fire');
await p.click('[data-x="res|line"]');await p.keyboard.type('Nonmagical');await p.click('[data-x="dis|line"]');await p.keyboard.type('Cold spells');await p.keyboard.press('Escape');
await p.fill('#dmg','15');await p.click('#dty >> text=Fire');assert.equal(await T('#dprev'),'15 → 7');await p.screenshot({path:SHOTS+'/schaden.png'});await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'33');
await p.fill('#dmg','5');await p.click('#dty >> text=Cold');await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'23');await p.waitForTimeout(2700);await p.click('[data-x="imm|line"]');await p.keyboard.type('poison');await p.keyboard.press('Escape');await p.fill('#dmg','9');await p.click('#dty >> text=Poison');assert.equal(await T('#dprev'),'9 → 0');await p.screenshot({path:SHOTS+'/immun.png'});await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'23');assert(!await p.isVisible('#conc.hit'));
await p.fill('#dmg','3');await p.click('[data-a=dtall]');await p.keyboard.type('acid');await p.keyboard.press('Enter');await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'20');
assert(await p.isVisible('#conc.hit'));await p.fill('#dmg','4');await p.click('[data-a=hp][data-x="-1"]');assert.equal(await cur(),'16');await p.click('[data-a=undo]');assert.equal(await cur(),'20');
await p.click('[data-a=fold][data-x="res.0"]');await p.fill('[data-b="res.0.txt"]','Tiefling');await p.fill('[data-b="res.0.link"]','a.b');await p.screenshot({path:SHOTS+'/offen.png'});await p.click('[data-a=fold][data-x="res.0"]');assert(await p.isVisible('a[href="https://a.b"]'));
await p.click('[data-a=hd][data-x=use]');assert.equal(await ev('S().hd.used'),1);await p.click('[data-a=rest][data-x=long]');assert.equal(await ev('S().used.reduce((a,b)=>a+b)'),0);
await p.click('[data-x="clsF|feat"]');await p.keyboard.type('Patreon');await p.click('[data-a=edit]');await p.keyboard.type('a.b');assert.equal(await p.inputValue('[data-b="clsF.0.link"]'),'a.b');await p.fill('[data-b="clsF.0.link"]','');await p.screenshot({path:SHOTS+'/stift.png'});await p.click('[data-a=edit]');await p.locator('[id^=e-]:has([data-b="clsF.0.name"]) [data-a=link]').click();await p.screenshot({path:SHOTS+'/link.png'});await p.keyboard.type('patreon.com/x');const n0=await p.locator('.ln').count();await p.click('#pop .o:has-text("Bless")');assert.equal(await p.locator('.ln').count(),n0+2);assert(await p.isVisible('#pop .o.on:has-text("Bless")'));await p.screenshot({path:SHOTS+'/link.png'});await p.click('#pop .o.on');assert.equal(await p.locator('.ln').count(),n0);await p.keyboard.press('Escape');assert.equal(await p.getAttribute('a.nmi','href'),'https://patreon.com/x');
await p.fill('[data-b="clsF.0.txt"]','lang');await p.click('[data-a=fold][data-x="clsF.0"]');assert.equal(await p.locator('[data-b="clsF.0.txt"]').count(),0);assert(await p.isVisible('a.nmi'));await p.screenshot({path:SHOTS+'/zu.png'});await p.click('[data-a=foldall][data-x=clsF]');assert.equal(await p.inputValue('[data-b="clsF.0.txt"]'),'lang');await p.waitForTimeout(150);await p.screenshot({path:SHOTS+'/auf.png'});
await p.click('.toc >> text=1st level');await p.waitForTimeout(900);await p.screenshot({path:SHOTS+'/s2.png'});await p.locator('.ln').last().click();await p.waitForTimeout(800);
// notes
await p.click('.seg >> text=Notes');await p.click('[data-a=newnote]');await p.click('#pop >> text=Markdown');await p.keyboard.type('Barovia');await p.fill('[data-b=text]','# Town\nThe **raven** sits');await p.click('[data-a=tag][data-x=Location]');
const [fc]=await Promise.all([p.waitForEvent('filechooser'),p.click('text=Insert image')]);await fc.setFiles(R+'/system/overlay/usr/share/icons/hicolor/256x256/apps/umbra.png');await p.waitForFunction(()=>document.querySelector('[data-b=text]').value.includes('img:'));await p.waitForTimeout(50);await p.click('text=Read');assert(await p.isVisible('.mdv img'));
await p.click('[data-a=newnote]');await p.click('#pop >> text=Character sheet');await p.keyboard.type('Borin');await p.fill('#nq','raven');assert.equal(await p.locator('.nit').count(),1);await p.click('.nit');await p.screenshot({path:SHOTS+'/n.png'});
await p.waitForTimeout(500);await p.reload();const [f2]=await Promise.all([p.waitForEvent('filechooser'),p.click('[data-a=cover]')]);await f2.setFiles(R+'/system/overlay/usr/share/icons/hicolor/256x256/apps/umbra.png');await p.waitForTimeout(900);await p.screenshot({path:SHOTS+'/c.png'});
await p.click('.cv');assert.equal(await v('[data-b=name]'),'Mira');assert.equal(await ev('C.notes.length'),2);
const [d]=await Promise.all([p.waitForEvent('download'),p.click('text=Export')]);await d.saveAs(DIR+'/kampagne.dnd');await p.click('text=‹ Campaigns');const [f3]=await Promise.all([p.waitForEvent('filechooser'),p.click('text=Open .dnd')]);await f3.setFiles(DIR+'/kampagne.dnd');await p.waitForSelector('text=is already here');await p.click('.dlg .pri');await p.waitForTimeout(400);await p.click('text=‹ Campaigns');assert.equal(await p.locator('.camp').count(),1);
await p.click('.cv');await p.waitForTimeout(300);await p.screenshot({path:SHOTS+'/s1.png'});
assert.deepEqual(errs,[]);console.log('OK');await c.close()})().catch(e=>{console.error(e);process.exit(1)});
