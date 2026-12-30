// Rechnungen in Zahlenfeldern des Charakterbogens (D-234): node tests/system/sheet_formeln.js (braucht Playwright)
const {chromium}=require('playwright'),assert=require('assert'),SH=process.env.SHOTS||require('os').tmpdir();
(async()=>{const c=await chromium.launch(),p=await c.newPage({viewport:{width:1300,height:900}});p.setDefaultTimeout(4000);const errs=[];p.on('pageerror',e=>errs.push(e.message));
await p.goto('file://'+require('path').resolve(__dirname,'../..')+'/system/overlay/usr/share/nocta/sheet/index.html');await p.click('text=New campaign');await p.fill('.dlg input','X');await p.click('.dlg .pri');
const E=f=>p.evaluate(f),v=q=>p.inputValue(q),F=n=>`[data-b="${n}"]`,put=async(n,t)=>{await p.click(F(n));await p.fill(F(n),t);await p.keyboard.press('Escape');await p.keyboard.press('Tab');await p.waitForTimeout(120)};
await put('level','5');await put('ab.wis.score','16');await put('ab.int.score','12');
// Rechnen
const R=async(t,x)=>assert.deepEqual(await E(`(c=>c&&{v:c.v})(calc(${JSON.stringify(t)}))`),x===null?null:{v:x},t);
for(const[t,x]of[['8+prof+wis',14],['8 + Proficiency bonus + Wisdom',14],['level/2+prof',5],['(level/2)*2',5],['-1+2*3',5],['min(wis,2)+10',12],['max(1; 2 ; wis)',3],['str score+wis score',26],['perception',3],['sleight of hand+1',1],['wis save+4',7],['8−2×3',2],['1/2*level',2],['12',null],['+3',null],['16/18',null],['',null],['spell+satk+dc',14]])await R(t,x);
for(const t of['8+','foo+1','wisx','(3+1','wis/0','2d6+3','3 4'])assert((await E(`calc(${JSON.stringify(t)})`)).err,t);
assert.deepEqual(await E('["2d6+3","30 ft","abc","1d8","-4"].map(N)'),[2,30,0,1,-4]);
// Tippen mit Vorschlägen, wie im Bild des Nutzers
await p.click(F('dc'));await p.keyboard.type('8+');assert(await p.isVisible('#pop >> text=Proficiency bonus'));await p.screenshot({path:SH+'/formel1.png'});await p.click('#pop >> text=Proficiency bonus');assert.equal(await v(F('dc')),'8+prof');await p.keyboard.type('+wisdom mo');await p.keyboard.press('Enter');assert.equal(await v(F('dc')),'8+prof+wis');assert.match(await p.textContent('#pop'),/= 14/);
await p.screenshot({path:SH+'/formel2.png'});await p.keyboard.press('Enter');await p.waitForTimeout(50);assert.equal(await v(F('dc')),'14');assert.equal(await p.locator('#pop').count(),0);
// rechnet mit, zeigt beim Bearbeiten die Rechnung, übersteht Speichern und Rückgängig
await put('ab.wis.score','18');assert.equal(await v(F('dc')),'15');assert.equal(await E('dc()'),15);await put('level','9');assert.equal(await v(F('dc')),'16');await p.click(F('dc'));assert.equal(await v(F('dc')),'8+prof+wis');await p.keyboard.press('Tab');
await E('flush()');await p.reload();await p.click('text=X');assert.equal(await v(F('dc')),'16');assert.equal(await E('S().dc'),'8+prof+wis');
// auf sich selbst, Kreis, unfertig
await put('dc','dc+1');assert.equal(await v(F('dc')),'13');await put('dc','8+');assert.equal(await v(F('dc')),'8+');assert.equal(await E('dc()'),12);assert.equal(await p.locator('.fxe').count(),1);await put('dc','');
await put('hp.max','temp hp+1');await put('hp.temp','max hp+1');assert.equal(await p.locator('.fxe').count(),2,await E('document.activeElement.dataset.b+JSON.stringify([S().hp,fxSee("hp.temp")])'));await put('hp.temp','');assert.equal(await v(F('hp.max')),'1');await put('hp.max','level*(6+con)');assert.equal(await v(F('hp.max')),'54');
await put('ab.str.score','15+2');assert.equal(await p.textContent('[data-c="mod:str"]'),'+3');await put('ab.str.score','10+str');assert.equal(await p.locator('.fxe').count(),1);await put('ab.str.score','10');
await put('ac.0.v','13+min(wis,2)');assert.equal(await v(F('ac.0.v')),'15');await put('speed','30 ft');assert.equal(await v(F('speed')),'30 ft');await put('speed','speed 30');await put('speed','30+10');assert.equal(await v(F('speed')),'40');await put('prof','level/2+1');assert.equal(await v(F('prof')),'+5');await put('prof','');
// Lange Rast füllt mit dem Ergebnis, PDF druckt es
await E("A.rest(null,'long')");assert.equal(await E('S().hp.cur'),'54');
// Spell attack bonus als Rechnung, steht bei Zauber-Angriffen von selbst und lässt sich ändern
await put('satk','prof+wis+1');assert.equal(await v(F('satk')),'+9');await p.click('[data-x="cantrips|spell0"]');await p.keyboard.type('Fire Bolt');await p.click('[data-x="cantrips.0|atk"]');assert.equal(await p.textContent('[data-c="tot:cantrips.0.bonus"]'),'= +9');assert.match(await p.textContent('[data-f="cantrips.0.bonus"]'),/Spell attack \+9/);
await p.click('[data-tok="cantrips.0.bonus"]');await p.keyboard.type('2');await p.keyboard.press('Enter');assert.equal(await p.textContent('[data-c="tot:cantrips.0.bonus"]'),'= +11');await p.keyboard.press('Escape');await put('satk','20');assert.equal(await p.textContent('[data-c="tot:cantrips.0.bonus"]'),'= +22');await p.locator('[data-x="cantrips.0|atk"]').scrollIntoViewIfNeeded();await p.screenshot({path:SH+'/formel3.png'});
await E('S().cantrips[0].bonus=[{k:"satk"}];render()');await p.click('[data-x="cantrips.0|atk"]');await p.click('[data-x="cantrips.0|save"]');assert.equal(await p.textContent('[data-c="tot:cantrips.0.bonus"]'),'= DC 12');await p.click('[data-x="cantrips.0|"]');assert.equal(await E('S().cantrips[0].bonus.length'),0);await p.click('[data-x="cantrips.0|atk"]');
await p.click('[data-x="atk|atk"]');await p.click('#pop .o >> text=Fire Bolt');assert.equal(await E('hit("atk.0")'),'+20 to hit');
// Mauszeiger auf einer Zahl: Name, Wert, Herkunft
const why=async(q,...x)=>{await p.mouse.move(2,2);await p.locator(q).first().scrollIntoViewIfNeeded();await p.waitForTimeout(80);for(let i=0;i<3;i++){await p.locator(q).first().hover();if(await p.waitForSelector('#why',{timeout:1500}).catch(()=>0))break;await p.mouse.move(2,2);await p.waitForTimeout(150)}const t=await p.locator('#why').allInnerTexts();for(const y of x)assert(t.join().replace(/\s+/g,' ').includes(y),q+': '+y+' in '+JSON.stringify(t))};
await put('dc','8+prof+strength');await why(F('dc'),'Spell save DC = 12','8+prof+strength','Number 8','Proficiency +4 level 9','STR +0 Strength 10');await p.screenshot({path:SH+'/warum1.png'});await put('dc','');await p.click('[data-a=cast][data-x=wis]');await why(F('dc'),'Spell save DC = 16','Base 8','WIS +4 Wisdom 18');
await p.click('[data-a=skill][data-x="Perception|2"]');await why('[data-c="sk:wis:Perception"]','Perception = +12','WIS +4 Wisdom 18','Proficiency ×2 +8 level 9');await why('[data-c="mod:wis"]','Wisdom modifier = +4');await why('[data-c="save:wis"]','WIS +4');await why('[data-c="init"]','DEX +0 Dexterity 10');await why(F('passive'),'= 22','Base 10');
await put('satk','prof+wis+1');await why('[data-c="tot:cantrips.0.bonus"]','To hit = +9','Spell attack +9 Proficiency +4, WIS +4, 1');await p.screenshot({path:SH+'/warum2.png'});await why('[data-f="cantrips.0.bonus"] .chip','Spell attack = +9');
await why('.ln.src','1 · Fire Bolt = +9 to hit','Used by');await E('S().links.push({n:7,a:S().atk[0].id,b:"f:ab.wis.score"});render()');await why('.ln:text-is("7"):not(.src)','7 · Wisdom score = 18');await why('.ln.src:text-is("7")','Used by: Fire Bolt');await p.screenshot({path:SH+'/warum3.png'});
await p.click(F('dc'));await p.waitForTimeout(400);assert.equal(await p.locator('#why').count(),0);await put('hp.max','foo+');await why(F('hp.max'),'I do not know');
// Fokus
await put('focus','Wand of Secrets');assert.equal(await E('nodeName("f:focus")'),'Spellcasting focus');
assert.deepEqual(errs,[]);await c.close();console.log('OK')})().catch(e=>{console.error(e);process.exit(1)});
