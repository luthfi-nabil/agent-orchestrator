
const $=id=>document.getElementById(id),page=+document.body.dataset.page,view=$('screen'),dlg=$('modal')
const e=s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;')
const btn=(label,action,kind='',off=false)=>`<button class="btn ${kind}" ${off?'disabled':''} onclick="${e(action)}">${label}</button>`
const options=(items,idx)=>items.map((n,i)=>`<option value="${i}" ${i===idx?'selected':''}>${e(n)}</option>`).join('')
const card=s=>`<section class="box stack">${s}</section>`,row=s=>`<div class="bar">${s}</div>`,grow='<span class="grow"></span>'
const notice=(s,k='note')=>`<div role="status" class="${k}">${s}</div>`
function ask(title,body,actions=''){
 dlg.innerHTML=`<div class="stack"><h2 id="question">${title}</h2>${body}${row(grow+btn(actions?'Cancel':'Close','dlg.close()')+actions)}</div>`
 if(!dlg.open)dlg.showModal()
}
const db=JSON.parse(sessionStorage.getItem('mock26')||'{}')
function persist(){sessionStorage.setItem('mock26',JSON.stringify(db))}
function appearance(){
 document.documentElement.dataset.theme=db.light?'light':'dark'
 document.body.classList.toggle('detached',!!db.detached)
 $('detach').textContent=db.detached?'Dock':'Detach'
 persist()
}
$('theme').onclick=()=>{db.light=!db.light;appearance()}
$('detach').onclick=()=>{db.detached=!db.detached;appearance()}
appearance()
let state=0,msg='',dirty=false
function states(names){
 $('scenario').innerHTML=options(names,0)
 $('scenario').onchange=()=>{state=+$('scenario').value;msg='';simulate();render()}
}
function guard(fn){
 if(!dirty)return fn()
 window.proceed=()=>{dirty=false;dlg.close();fn()}
 ask('Discard unsaved edits?','Your last saved version will stay intact.',btn('Discard edits','proceed()','danger'))
}
document.querySelectorAll('#rail a').forEach(a=>a.onclick=ev=>{ev.preventDefault();guard(()=>location.href=a.href)})
$('reset').onclick=()=>guard(()=>{sessionStorage.removeItem('mock26');location.href=location.pathname})
function done(message,kind='good'){dlg.close();msg=notice(message,kind);render()}

