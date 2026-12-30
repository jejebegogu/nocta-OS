// Attacken im Charakterbogen (D-234): Einträge beim Tippen, Situational damage, Attack roll und Saving throw zusammen, Range
const {chromium}=require('playwright'),assert=require('assert'),SH=process.env.SHOTS||require('os').tmpdir();
(async()=>{const c=await chromium.launch(),p=await c.newPage({viewport:{width:1300,height:900}});p.setDefaultTimeout(4000);const errs=[];p.on('pageerror',e=>errs.push(e.message));
await p.goto('file://'+require('path').resolve(__dirname,'../..')+'/system/overlay/usr/share/nocta/sheet/index.html');await p.click('text=New campaign');await p.fill('.dlg input','X');await p.click('.dlg .pri');await p.waitForSelector('[data-x="atk|atk"]');
const E=f=>p.evaluate(f),T=q=>p.textContent(q),K=t=>p.keyboard.type(t),B=n=>`[data-b="${n}"]`,X=x=>p.click(`[data-x="${x}"]`),shot=n=>p.locator('#e-'+'q0').screenshot({path:SH+'/'+n+'.png'});
await E(`(()=>{const s=S();s.level=5;s.castAb='wis';s.ab.wis.score=16;for(const[l]of LK)if(s[l]&&!['atk','spells','cantrips'].includes(l)&&!s[l].length&&/^(raceF|subF|clsF)$/.test(l))s[l].push({id:'x'+l,name:'Stone '+l,txt:'',open:false});render()})()`);
const lists=await E(`LK.map(x=>x[0]).filter(l=>S()[l].some(e=>e.name.startsWith('Stone ')))`);assert(lists.length===3,lists.join());
// Tippen filtert, Features sind dabei, Getipptes bleibt stehen
await X('atk|atk');await E(`S().atk[0].id='q0';render()`);await p.click(B('atk.0.name'));await K('Stone');
assert.equal(await p.locator('#pop .o').count(),lists.length);await p.screenshot({path:SH+'/att1.png'});
await K('fist');assert.equal(await p.locator('#pop').count(),0);assert.equal(await E('S().atk[0].name'),'Stonefist');assert.equal(await E('S().links.length'),0);
await p.fill(B('atk.0.name'),'Stone');await p.keyboard.press('ArrowDown');await p.keyboard.press('Enter');assert.equal(await E('S().links.length'),1);assert.match(await E('S().atk[0].name'),/^Stone ./);
// Range
await p.click(B('atk.0.range'));await p.click('#pop >> text=30/120 ft');assert.equal(await E('S().atk[0].range'),'30/120 ft');
// Situational damage
await p.click('[data-tok="atk.0.dmg"]');await K('1d10+');await p.keyboard.press('Escape');await p.click('[data-a=sitadd][data-x="atk.0"]');await K('1d6+');await p.keyboard.press('Escape');await p.fill(B('atk.0.sit.0.n'),'target is prone');await p.keyboard.press('Tab');
assert.equal(await E('tot("atk.0.dmg")'),'= 1d10');await p.click('[data-a=sitt][data-x="atk.0|0"]');assert.equal(await E('tot("atk.0.dmg")'),'= 1d10 + 1d6');assert.equal(await T('[data-c="tot:atk.0.dmg"]'),'= 1d10 + 1d6');
assert.deepEqual(await E('whyTot("atk.0.dmg").map(r=>r[0]).includes("target is prone")'),true);
// Beides zusammen, jeder für sich situational
await X('atk.0|save');assert.equal(await E('S().atk[0].roll'),'both');await p.click('[data-tok="atk.0.bonus"]');await K('6+');await p.keyboard.press('Escape');await X('atk.0.sv|con');
assert.equal(await E('hit("atk.0")'),'+6 to hit · CON save, DC 14');
await p.click('[data-a=whent][data-x="save|atk.0"]');assert.equal(await E('hit("atk.0")'),'+6 to hit · CON save, DC 14 (situational)');await K('target is prone');await p.keyboard.press('Tab');
await p.click('[data-a=whent][data-x="atk|atk.0"]');await K('when hidden');await p.keyboard.press('Tab');assert.equal(await E('hit("atk.0")'),'+6 to hit when hidden · CON save, DC 14 when target is prone');
await shot('att2');assert.match(await E('pdfHtml()'),/\+1d6 when target is prone/);assert.match(await E('pdfHtml()'),/30\/120 ft/);
// Zugeklappt: alles in der kurzen Zeile, Use schaltet den Zusatz ab
await E('S().atk[0].open=false;render()');await shot('att3');assert.match(await T('#e-q0 .spl'),/CON save, DC 14 when target is prone · 1d10 \+ 1d6 · 30\/120 ft/);
await p.mouse.move(2,2);await E('document.querySelector("#e-q0").scrollIntoView({block:"center"})');await p.waitForTimeout(300);await p.hover('#e-q0 .spl [data-c^=dmg]');await p.waitForTimeout(500);await p.screenshot({path:SH+'/att4.png'});assert.match(await T('#why'),/target is prone/);
await p.click('#e-q0 .useb');assert.match(await T('#toast'),/1d10 \+ 1d6/);assert.equal(await E('S().atk[0].sit[0].up'),false);
await p.click('#e-q0 [data-a=sitt]');assert.equal(await E('S().atk[0].sit[0].up'),true);await p.click('[data-a=endturn]');await p.click('[data-a=endturn]');assert.equal(await E('S().atk[0].sit[0].up'),false);
// Zurück auf einen: Text des anderen verschwindet, sein DC wird der eigene
await E('S().atk[0].open=true;S().atk[0].dc=[{k:"flat",v:"17"}];render()');await X('atk.0|atk');assert.equal(await E('hit("atk.0")'),'CON save, DC 17 when target is prone');await X('atk.0|');assert.equal(await E('hit("atk.0")+JSON.stringify(S().atk[0].when)'),'{}');
// Zauber: Vorgabe für beide, beim Verknüpfen kommt alles mit, Zusätze aus
await E('A.add(null,"spells","spell1")');await E(`(()=>{const e=S().spells[0];Object.assign(e,{id:'sp',name:'Ice Knife',open:true,roll:'atk',bonus:[{k:'satk'}],sv:'dex',range:'60 ft',dmg:[{k:'dice',v:'1d10'}],sit:[{n:'cold',dmg:[{k:'dice',v:'2d6'}],up:true}]});render()})()`);
await X('spells.0|save');assert.equal(await E('hit("spells.0")'),'+6 to hit · DEX save, DC 14');assert.equal(await E('tot("spells.0.dmg")'),'= 1d10 + 2d6');
await X('atk|atk');await K('ice');await p.click('#pop .o');assert.equal(await E('hit("atk.1")+tot("atk.1.dmg")+S().atk[1].range+S().atk[1].sit.length'),'+6 to hit · DEX save, DC 14= 1d1060 ft1');
// Magical oder nonmagical: Vorgabe je nach Eintrag, umschaltbar, Verknüpfen übernimmt es
await E('S().spells[0].types=["Cold"];S().atk[0].types=["Slashing","Healing"];S().atk[0].open=true;render()');
assert.equal(await E('tyL(S().spells[0])+"|"+tyL(S().atk[0])'),'Cold|Slashing,Healing');assert.equal(await p.locator('[data-a=tmag][data-x^="atk.0.types"]').count(),1);
await p.click('[data-a=tmag][data-x="atk.0.types|0"]');await p.click('[data-a=tmag][data-x="spells.0.types|0"]');assert.equal(await E('tyL(S().spells[0])+"|"+tyL(S().atk[0])'),'nonmagical cold|magical slashing,Healing');await shot('att5');
assert.match(await E('pdfHtml()'),/magical slashing/);await p.click('[data-a=tmag][data-x="spells.0.types|0"]');await X('atk|atk');await K('ice');await p.click('#pop .o');assert.equal(await E('tyL(S().atk[2]).join()'),'magical cold');
await p.click('[data-a=tdel][data-x="atk.0.types|0"]');assert.equal(await E('JSON.stringify(S().atk[0].mag)'),'{}');
// Cover bei Effects, auch unter „full“
await E('S().atk[0].fx=[];render()');await p.click('[data-fx="atk.0.fx"]');await K('Ful');await p.click('#pop >> text=Total cover');await p.keyboard.press('Escape');assert.equal(await E('S().atk[0].fx[0].n'),'Total cover');
for(const[t,x]of[['3/4','Three-quarters cover'],['full cover','Total cover'],['ful','Total cover'],['half cover','Half cover'],['pron','Prone'],['burnt','Burning'],['on fire','Burning'],['pushed','Push'],['slow','Speed reduced'],['turned into a frog','Turned into a frog'],['Sundered','Sundered']]){await E('S().atk[0].fx=[];render()');await p.click('[data-fx="atk.0.fx"]');await K(t);if(t==='3/4')await p.screenshot({path:SH+'/att6.png'});await p.keyboard.press('Enter');assert.equal(await E('S().atk[0].fx[0].n'),x,t);await p.keyboard.press('Escape')}
await p.click('[data-fx="atk.0.fx"]');await K('sund');assert.match(await T('#pop'),/Sundered.*your own/);await p.keyboard.press('Escape');
// Dieselbe Resistance von Class und Race halbiert nur einmal
assert.deepEqual(await E(`(()=>{const s=S(),o=s.res;s.res=['Fire','Fire (race)'].map((name,i)=>({id:'r'+i,name,txt:'',open:false}));ui.dt='Fire';const r=[dmod('Fire'),taken(21)];s.res=o;ui.dt='';return r})()`),['½',10]);
// Subclass: Feld, eigener Kasten, Verschieben per Knopf und Ziehen, Links bleiben
await p.fill(B('subclass'),'Circle of Stone');await p.keyboard.press('Tab');assert.equal(await E('S().subclass'),'Circle of Stone');await E(`(()=>{const s=S();s.clsF=[{id:'c1',name:'Stone Shards',link:'',txt:'',open:true},{id:'c2',name:'Rocky Hideaway',link:'',txt:'',open:false}];s.links=[{n:9,a:'q0',b:'c1'}];render()})()`);
await p.click('[data-a=movef][data-x="c1|sclF"]');assert.equal(await E('S().sclF.map(e=>e.id)+"|"+S().clsF.map(e=>e.id)+"|"+S().links.length'),'c1|c2|1');assert((await p.locator('#e-c1 .ln').count())>0);
await E('document.querySelector("#s-sclf").scrollIntoView({block:"center"})');await p.waitForTimeout(400);{const a=await p.locator('#e-c2').boundingBox(),b=await p.locator('#s-sclf').boundingBox();await p.mouse.move(a.x+4,a.y+a.height-3);await p.mouse.down();await p.mouse.move(a.x+20,a.y+30,{steps:4});await p.mouse.move(b.x+40,b.y+12,{steps:6});await p.screenshot({path:SH+'/sub1.png'});await p.mouse.up();await p.waitForTimeout(250)}
assert.equal(await E('S().sclF.map(e=>e.id)+"|"+S().clsF.length'),'c1,c2|0');await p.screenshot({path:SH+'/sub2.png'});assert.match(await E('pdfHtml()'),/Subclass features/);await E('S().apa="2"');assert.match(await E('pdfHtml()'),/Attacks per action/);
await X('atk|atk');await K('rocky');assert.match(await T('#pop .o'),/Subclass feature/);await p.keyboard.press('Escape');
// Extra Attack: eine Action für mehrere Angriffe, Zauber zählen nicht mit
await E(`(()=>{const s=S();s.turn={...TURN};s.links=[{n:1,a:'w3',b:'sp'}];s.atk=['w1','w2','w3'].map(id=>({...entry.atk(),id,name:id,open:false}));render()})()`);await p.fill(B('apa'),'3');await p.keyboard.press('Tab');
const tu=()=>E('S().turn.a+"/"+S().turn.xa'),use=i=>p.locator(`#e-${i} .useb`).click();await use('w1');assert.equal(await tu(),'1/2');assert.match(await T('#toast'),/2 more attacks/);assert.equal((await T('#e-w2 .useb')).trim(),'Use · 2 left');assert.equal((await T('#e-w3 .useb')).trim(),'Use');await p.locator('#e-w1').scrollIntoViewIfNeeded();await p.screenshot({path:SH+'/xa.png'});
await use('w3');assert.equal(await tu(),'1/2');await use('w2');await use('w1');assert.equal(await tu(),'1/0');await use('w1');assert.equal(await tu(),'1/0');assert.match(await T('#toast'),/no action was left/);
await E('S().turn.xa=2;render()');await p.click('[data-a=endturn]');await p.click('[data-a=endturn]');assert.equal(await tu(),'0/0');
// Verknüpfte Spells zeigen ihr Level, „Use“ zieht einen Slot ab und fragt welchen
await E(`(()=>{const s=S();s.turn={...TURN};s.table={5:['','2','1','','','','','','','']};s.used=[0,0,0,0,0,0,0,0,0,0];s.level='5';s.links=[];s.atk=[];Object.assign(s.spells[0],{name:'Earth Tremor',lvl:1,roll:'save',bonus:[{k:'dc'}],dmg:[{k:'dice',v:'1d6'},{k:'dice',v:'1d6',per:1}],sit:[],conc:false});s.cantrips=[{...JSON.parse(JSON.stringify(s.spells[0])),id:'ca',name:'Earth Spike',lvl:0,dmg:[{k:'dice',v:'1d8'}]}];render()})()`);
await X('atk|atk');await K('earth');assert.deepEqual(await p.locator('#pop .o small').allTextContents(),['1st level spell','Cantrip']);await p.click('#pop >> text=Earth Tremor');assert.equal(await T('.lvc'),'1st level');
await p.locator('[data-b="atk.0.name"]').scrollIntoViewIfNeeded();await p.click('[data-a=useit][data-x="atk.0"]');const sl=await p.locator('#pop .o').allTextContents();assert.match(sl.join('|'),/Level 1 · 1d6.*Level 2 · 2d6/);await p.screenshot({path:SH+'/lvl.png'});
await p.click('#pop >> text=Level 2');assert.equal(await E('S().used.join("")+S().turn.a+S().turn.xa'),'001000000010');assert.match(await T('#toast'),/2nd level slot · 2d6/);
await E('S().atk[0].dmg.push({k:"flat",v:"3"});render()');assert.equal(await E('castDmg("atk.0",S().spells[0],2)'),'2d6 + 3');
await E('S().atk[0].open=false;render()');assert.equal(await T('.lvc'),'1st level');await X('atk|atk');await K('spike');await p.click('#pop .o');assert.equal(await p.locator('.lvc').last().textContent(),'Cantrip');
// „each lvl“ an einer Attacke mit Spell zählt nach Slot, nicht nach Charakterlevel; ohne Spell weiter nach Level
await E(`(()=>{const s=S();s.level='10';s.links=[{n:1,a:'t1',b:'sp'}];const d=()=>[{k:'dice',v:'1d6'},{k:'dice',v:'1d6',per:1}];s.atk=['t1','t2'].map(id=>({...entry.atk(),id,name:id,dmg:d()}));render()})()`);
assert.deepEqual(await E('[tot("atk.0.dmg"),castDmg("atk.0",S().spells[0],1),castDmg("atk.0",S().spells[0],2),castDmg("atk.0",S().spells[0],3),tot("atk.1.dmg")]'),['= 1d6','1d6','2d6','3d6','= 10d6']);
// Speicherort: Fenster zuerst, Abbrechen speichert nichts
assert(await E('isSecureContext&&typeof showSaveFilePicker==="function"'));
await E(`window.W=[];window.showSaveFilePicker=async o=>{W.push(o.suggestedName);if(window.NO)throw new DOMException('x','AbortError');return{name:'Mein.dnd',createWritable:async()=>({write:async b=>W.push(b),close:async()=>{}})}}`);
await p.click('text=Export .dnd');await p.waitForSelector('#toast >> text=Saved as Mein.dnd');assert.equal(await E('W[0]+JSON.parse(W[1]).format'),'X.dndnocta-sheets');
await E('W.length=0;window.NO=1;document.querySelector("#toast")?.remove()');await p.click('text=Export .dnd');await p.waitForTimeout(200);assert.equal(await E('W.length+"|"+!!document.querySelector("#toast")'),'1|false');
// PDF in Stücken an den gewählten Ort
await E(`W.length=0;window.NO=0;document.documentElement.dataset.noctaLinks='1';addEventListener('nocta-pdf',e=>{const m=JSON.parse(e.detail),b='%PDF-abcdef';dispatchEvent(new CustomEvent('nocta-pdf-done',{detail:JSON.stringify({id:m.id,ok:true,...(m.html?{kept:'k',size:b.length}:{data:btoa(b.slice(m.at,m.at+4))})})}))})`);
await p.click('text=Export PDF');await p.waitForSelector('#toast >> text=Open PDF');assert.equal(await E('W[1].text()'),'%PDF-abcdef');
// Alte Dateien
assert.equal(await E(`(()=>{const c={sheet:JSON.parse(JSON.stringify(S())),notes:[]};c.sheet.atk=[{id:'o',name:'Old',open:false,bonus:[],dmg:[],types:[],txt:''}];full(c);return c.sheet.atk[0].roll+'|'+c.sheet.atk[0].range})()`).catch(e=>'x'+e.message.slice(0,80)),'atk|');
assert.deepEqual(errs,[]);await c.close();console.log('sheet_attacken: OK')})().catch(e=>{console.error(e);process.exit(1)});
