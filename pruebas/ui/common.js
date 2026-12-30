const wait=ms=>new Promise(r=>setTimeout(r,ms)); const $=i=>document.getElementById(i);
const until=async(f,n=200)=>{for(let i=0;i<n;i++){if(f())return true;await wait(50)}throw new Error('tiempo agotado: '+f)};
const idle=async()=>{await wait(250);await until(()=>$('busy').hidden);await wait(150)};
const btn=(t,root=document)=>[...root.querySelectorAll('button')].find(b=>b.textContent.trim().startsWith(t));
const st=()=>({titulo:$('slicy-title').textContent,texto:$('slicy-text').textContent,toast:$('toast').className+': '+$('toast').textContent,arbol:$('tree').innerText,diag:$('report').innerText,metricas:$('metrics').innerText.replace(/\n/g,' '),pendiente:$('pending').hidden?null:$('pending-title').textContent});
const drop=p=>window.__TAURI__.event.emit('tauri://drag-drop',{paths:[p],position:{x:1,y:1}});
