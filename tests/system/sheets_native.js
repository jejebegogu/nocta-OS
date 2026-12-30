// Native Charakterbogen-App (D-235) gegen die HTML-Fassung: node tests/system/sheets_native.js <Testbau von nocta-sheets>
//   Testbau: cmake -S apps/sheets -B /tmp/b -DTESTHOOK=ON && cmake --build /tmp/b     Braucht Playwright, Pillow und Xvfb.
// Dieselbe .dnd mit allem, was es gibt: gleiche Rechenwerte, nichts verloren nach Einlesen und Ausgeben, und die HTML-Fassung liest das Ergebnis wieder.
const {chromium}=require('playwright'),path=require('path'),os=require('os'),fs=require('fs'),assert=require('assert'),{spawnSync,spawn}=require('child_process');
const R=path.resolve(__dirname,'../..'),BIN=path.resolve(process.argv[2]||'/tmp/b/nocta-sheets'),D=fs.mkdtempSync(path.join(os.tmpdir(),'sheets-')),FILE=D+'/voll.dnd';
const values=()=>{const o={},s=S(),L9=[1,2,3,4,5,6,7,8,9],put=(k,v)=>o[k]=v,c=t=>{const m=/^([+−]?)(\d+)$/.exec(t);return m?(m[1]==='−'?-1:1)*m[2]:t};
 for(const k in AB){put('mod '+k,mod(k));for(const n of SK[k])put('skill '+n,c(comp('sk:'+k+':'+n)))}
 put('prof',prof());put('dc',dc());put('satk',satk());put('passive',+AUTO.passive());put('hd',hdMax());put('slots',L9.map(slots));put('own',[...owned().keys()].map(t=>t+dmod(t)));put('toc',[...document.querySelectorAll('.toc button')].map(b=>b.dataset.x));
 for(const l of['atk','cantrips','spells'])s[l].forEach((e,i)=>{const p=l+'.'+i;put(e.id,[hit(p),tot(p+'.dmg'),tot(p+'.dmg',5),e.fx.map(fxT),[...e.bonus,...e.dmg].map(pn),costOf(e,l)])});
 for(const x of fols(s))put('fol '+x.e.id,[folName(x.e),folTxt(x.p)]);
 for(const[l]of LK)for(const e of s[l]){const b=s.links.find(x=>x.b===e.id),a=s.links.filter(x=>x.a===e.id),w=url(getWeb(e.id));put('badge '+e.id,b||a.length||w?[w,b?b.n:0,a.map(x=>x.n)]:null)}
 for(const l of s.links)put('name '+l.a+l.b,[l.n,nodeName(l.a),nodeName(l.b)]);return o};
(async()=>{
 assert.equal(spawnSync('python3',[__dirname+'/sheets_voll.py',FILE]).status,0,'sheets_voll.py');
 const X=spawn('Xvfb',[':78','-screen','0','1600x1000x24'],{stdio:'ignore'});await new Promise(r=>setTimeout(r,900));
 fs.mkdirSync(D+'/run',{mode:0o700});
 // Steht für das Speicherfenster von nocta-files: wählt D/Ziel und lässt die Endung weg
 fs.mkdirSync(D+'/Ziel');fs.writeFileSync(D+'/wahl','#!/usr/bin/env python3\nimport json,sys\no=json.loads(sys.argv[2])\nif o["mode"]!="save":sys.exit(1)\nopen("'+D+'/gefragt","a").write(o["folder"]+"|"+o["name"]+"\\n")\nprint(json.dumps({"paths":["'+D+'/Ziel/"+o["name"].rsplit(".",1)[0]]}))\n',{mode:0o755});
 const r=spawnSync(BIN,[FILE],{env:{...process.env,NOCTA_FILES:D+'/wahl',HOME:D,XDG_DATA_HOME:D+'/share',XDG_RUNTIME_DIR:D+'/run',DISPLAY:':78',QT_QPA_PLATFORM:'xcb',NOCTA_SHEETS_TEST:__dirname+'/sheets_native.qml'},encoding:'utf8',timeout:120000});X.kill();
 const out=r.stdout+r.stderr,bad=out.split('\n').filter(l=>/FAILED|TIMEOUT|Error|Unable|Cannot|undefined/.test(l)&&!/VALUES/.test(l));
 assert(/DONE/.test(out)&&!bad.length,out.replace(/.*VALUES.*/,'').slice(-3000));
 const native=JSON.parse(/VALUES (\{.*\})/.exec(out)[1]);
 const c=await chromium.launch(),p=await c.newPage({viewport:{width:1500,height:950}}),errs=[];p.on('pageerror',e=>errs.push(e.message));p.setDefaultTimeout(5000);
 const load=async f=>{const[x]=await Promise.all([p.waitForEvent('filechooser'),p.click('text=Open .dnd')]);await x.setFiles(f);await p.waitForTimeout(500);if(await p.locator('.dlg').count())await p.click('.dlg .pri');await p.waitForTimeout(500)};
 await p.goto('file://'+R+'/system/overlay/usr/share/nocta/sheet/index.html');await load(FILE);
 const html=await p.evaluate(`(${values})()`);
 for(const k of new Set([...Object.keys(html),...Object.keys(native)]))assert.deepEqual(native[k],html[k],k);
 // Der erste gespeicherte Stand (vor den Klicks) ist die Kampagne aus der Datei, nur um neue Felder ergänzt
 const src=JSON.parse(fs.readFileSync(FILE)),alt=D+'/share/nocta/sheets/',first=JSON.parse(fs.readFileSync(alt+'alt/'+fs.readdirSync(alt+'alt')[0]));
 const inside=(a,b,w)=>{if(a&&typeof a==='object'){for(const k in a)inside(a[k],b&&b[k],w+'.'+k)}else assert.deepEqual(b,a,w)};inside({...src.campaign,changed:0},{...first,changed:0},'campaign');
 // Bilder bleiben Byte für Byte, und die HTML-Fassung liest, was die native ausgibt
 const asked=fs.readFileSync(D+'/gefragt','utf8').trim().split('\n');assert.equal(asked[0],D+'/Downloads|Curse of Strahd.dnd');assert(asked[1].startsWith(D+'/Ziel|')&&asked[1].endsWith('.pdf'),asked[1]);assert(fs.existsSync(D+'/Ziel/'+asked[1].split('|')[1]),'PDF at the chosen place');
 const exp=D+'/Ziel/Curse of Strahd.dnd',back=JSON.parse(fs.readFileSync(exp));assert.deepEqual(back.images,src.images);
 await p.click('text=‹ Campaigns');await load(exp);assert.equal(await p.evaluate('C.notes.length+S().links.length+Object.keys(imgs).filter(k=>imgs[k]).length'),back.campaign.notes.length+back.campaign.sheet.links.length+4);assert.deepEqual(errs,[]);await c.close();
 const pdf=fs.readFileSync(D+'/Downloads/Bogen.pdf','latin1');assert(pdf.split('/Subtype /Link').length>40,'links in the PDF');assert(/\/URI \(https:\/\/www\.dandwiki\.com\/wiki\/Dwarf_\\\(5e\\\)#:~:text=/.test(pdf));
 console.log('OK, '+Object.keys(html).length+' Werte gleich');
})().catch(e=>{console.error(e);process.exit(1)});
