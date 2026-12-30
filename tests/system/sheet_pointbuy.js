// Point Buy im Charakterbogen (D-234): node tests/system/sheet_pointbuy.js (braucht Playwright)
const {chromium}=require('playwright'),assert=require('assert');(async()=>{const c=await chromium.launch(),p=await c.newPage({viewport:{width:1300,height:900}});p.setDefaultTimeout(4000);const errs=[];p.on('pageerror',e=>errs.push(e.message));
await p.goto('file://'+require('path').resolve(__dirname,'../..')+'/system/overlay/usr/share/nocta/sheet/index.html');await p.click('text=New campaign');await p.fill('.dlg input','X');await p.click('.dlg .pri');
const E=f=>p.evaluate(f),B=(k,d)=>p.click(`[data-p=base][data-k=${k}][data-d="${d}"]`),L=()=>p.textContent('.left');
await p.click('text=Point buy');
await p.click('[data-i=race]');await p.keyboard.type('tortle');await p.click('.rl >> text=Tortle Package');
for(let i=0;i<7;i++)await B('str',1);assert.equal(await L(),'18 of 27 points left');assert(await p.isDisabled('[data-p=base][data-k=str][data-d="1"]'));
for(const k of['con','wis'])for(let i=0;i<7;i++)await B(k,1);assert.equal(await L(),'0 of 27 points left');assert(await p.isDisabled('[data-p=base][data-k=dex][data-d="1"]'));
await p.click('[data-p=apply]');assert.deepEqual(await E('Object.values(S().ab).map(a=>a.score)'),['17','8','15','8','16','8']);assert.equal(await E('S().race'),'Tortle');
await p.keyboard.press('Control+z');assert.equal(await E('S().ab.str.score+S().race+S().pb'),'10null');await p.keyboard.press('Control+Shift+z');
// wieder öffnen: Stand ist da; flex
await p.click('text=Point buy');assert.equal(await L(),'0 of 27 points left');await p.click('[data-i=race]');await p.keyboard.type('tortle motm');await p.keyboard.press('Enter');
await p.click('[data-k="0|wis"]');assert(await p.isDisabled('[data-k="1|wis"]'));await p.click('[data-k="1|con"]');assert.equal(await p.textContent('[data-row=wis] .t'),'17');await p.click('text=+1 / +1 / +1');assert(await p.isVisible('text=still have a race bonus'));
// eigene Rasse + eigene Kosten
await p.click('[data-i=race]');await p.click('.rl >> text=Custom race');await p.keyboard.type('Pilzwesen');for(let i=0;i<3;i++)await p.click('[data-p=own][data-k=cha][data-d="1"]');assert.equal(await p.inputValue('[data-i=cname]'),'Pilzwesen');
await p.click('.seg >> text=Custom');await p.fill('[data-i=budget]','40');await p.keyboard.press('Tab');await p.waitForTimeout(80);await p.fill('[data-i=max]','18');await p.keyboard.press('Enter');await p.waitForTimeout(80);assert.equal(await L(),'13 of 40 points left');
await p.fill('[data-i=c16]','10');await p.keyboard.press('Tab');await p.waitForTimeout(80);assert.equal(await E('document.activeElement.dataset.i'),'c17');await B('str',1);assert.equal(await L(),'12 of 40 points left');
await p.fill('[data-i=budget]','20');await p.keyboard.press('Enter');await p.waitForTimeout(80);assert(await p.isDisabled('[data-p=apply]'));await p.fill('[data-i=budget]','40');await p.keyboard.press('Enter');await p.waitForTimeout(80);
await p.click('[data-p=apply]');assert.deepEqual(await E('[S().ab.cha.score,S().race,S().subrace,S().ab.str.score]'),['11','Pilzwesen','','16']);
// Subrace, Abbrechen, Speichern über Neuladen
await p.click('text=Point buy');await p.click('[data-i=race]');await p.keyboard.type('hill');await p.keyboard.press('Enter');await p.keyboard.press('Escape');assert.equal(await E('S().race'),'Pilzwesen');
await p.click('text=Point buy');await p.click('[data-i=race]');await p.keyboard.type('hill');await p.keyboard.press('Enter');await p.click('[data-p=apply]');assert.deepEqual(await E('[S().race,S().subrace]'),['Dwarf','Hill']);
await E('flush()');await p.reload();await p.click('text=X');assert.equal(await E('S().pb.race+S().pb.rules.cost[16]'),'Dwarf, Hill (PHB)10');
await p.setViewportSize({width:480,height:700});await p.click('text=Point buy');
assert.deepEqual(errs,[]);await c.close();console.log('OK')})().catch(e=>{console.error(e);process.exit(1)})
