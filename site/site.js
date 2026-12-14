{
const $=s=>document.querySelector(s), guide='https://github.com/diantowa/dragizy/blob/main/CONTRIBUTING.md#';

$('#long').innerHTML=[
 ['ar x some-app.deb','Open the archive'],
 ['tar xf data.tar.xz','Unpack the app inside it'],
 ['ldd opt/SomeApp/some-app | grep "not found"','Look for libraries you don’t have'],
 ['cp -r opt/SomeApp ~/.local/opt/','Pick a place for it and hope that was right'],
 ['nano ~/.local/share/applications/some-app.desktop','Write its menu entry by hand'],
 ['cp usr/share/icons/… ~/.local/share/icons/…','Find the icon, copy it to the same odd path'],
 ['rm -r opt usr control.tar.xz data.tar.xz debian-binary','Clean up, then do it all again for the next version'],
].map(([c,n])=>`<li><code>${c}</code><span>${n}</span></li>`).join('');

$('#no').innerHTML=['This app is made for another kind of computer (arm64).','Demo VPN needs parts that run for the whole system.','This package is not an app: it has nothing to open or to run.']
 .map(t=>`<li><svg viewBox="0 0 48 48" aria-hidden="true"><path fill="currentColor" d="M20.500 6.200a4 4 0 0 1 7 0l16.300 29.600a4 4 0 0 1-3.500 6H7.700a4 4 0 0 1-3.500-6z"/><path d="M24 17v12" stroke="#fafafa" stroke-width="4" stroke-linecap="round"/><circle cx="24" cy="35.500" r="2.400" fill="#fafafa"/></svg><h3>This app can’t be installed</h3><p>${t}</p></li>`).join('');

$('#grid').innerHTML=[
 ['','Opens .deb files','Apps and terminal programs, into your home folder, without a password.','52% 30%'],
 ['try-a-real-package','Try one real app','Open a .deb you use and report what happened, also when it just worked.','No code, ten minutes'],
 ['paste-a-command','Read a pasted command','Turn “sudo dnf install vlc” into an icon, without running the text.','Rust, a new file'],
 ['','Checks before you drag','Wrong computer, missing library, no app inside.','60% 40%'],
 ['rpm-files','Hand over .rpm files','Through the system’s package manager, with real progress in the bar.','Planned for 0.3. Rust, starts in src/system.rs'],
 ['','Adds what is missing','One button, if your system has the library. Your system asks for the password.','35% 72%'],
 ['appimage','Take in AppImages','Read the name and icon, move it into place, add it to the menu.','Planned for 0.3. Rust, next to src/archive.rs'],
 ['','Knows your system’s version','When the file can’t work, you get the app your system has. openSUSE first.','90% 20%'],
 ['app-updates','Announce app updates','Only with a list the maker signed, and always asking first.','Rust and signatures'],
 ['','The Applications window','Everything you installed in one place. Drag an app to the trash to remove it.','75% 62%'],
 ['terminal','Work in the terminal','Install, list and remove without a window, also where there is no desktop.','Planned for 0.4. Rust, uses src/lib.rs'],
 ['','Shows every step','What it unpacks, downloads and installs, while it happens.','48% 75%'],
 ['','Mouse or keyboard','Drag, double-click or Enter, in light and dark.','20% 45%'],
 ['fedora-ubuntu','Your distribution','Run it on Fedora, Ubuntu or Arch and fix what breaks.','Packaging'],
 ['','Updates itself','It says when there is a newer Dragizy. You press Update.','66% 35%'],
 ['other-languages','Speak your language','Tell us which text confused you. Translating starts with 0.3.','Words, no code'],
].map(([id,h,p,x])=>id?`<li><a class="open${id==='try-a-real-package'?' easy':''}" href="${guide+id}"><h3>${h}</h3><p>${p}</p><small>${x}</small></a></li>`:`<li><div class="done" style="--at:${x}"><h3>${h}</h3><p>${p}</p></div></li>`).join('');

// Where each part of a package goes. The bands show one picture, cut into paths.
{
 const parts=[['The app itself','opt/Demo/','~/.local/opt/demo/','Your app folder',150,0],['Its menu entry','usr/share/applications/','~/.local/share/applications/','Your app menu',62,196],['Its icon','usr/share/icons/','~/.local/share/icons/','Next to its name',62,312]];
 const x1=292,x2=838,c=(x1+x2)/2; let y=62,clip='',left='',right='';
 for(const [a,p,q,b,h,to] of parts){clip+=`<path d="M${x1} ${y}C${c} ${y} ${c} ${to} ${x2} ${to}V${to+h}C${c} ${to+h} ${c} ${y+h} ${x1} ${y+h}Z"/>`;
  left+=`<text x="0" y="${y+h/2-3}">${a}</text><text class="p" x="0" y="${y+h/2+20}">${p}</text>`;
  right+=`<text x="${x2+26}" y="${to+h/2-3}">${b}</text><text class="p" x="${x2+26}" y="${to+h/2+20}">${q}</text>`; y+=h+14}
 const h=54,e=640,t=440,m=(x1+e)/2;
 $('#flow').innerHTML=`<defs><clipPath id="c">${clip}</clipPath><pattern id="s" width="9" height="9" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="1.500" height="9" fill="#8b92a3"/></pattern></defs>
 <image href="art/lanes.webp" x="${x1}" y="-10" width="${x2-x1}" height="400" preserveAspectRatio="xMidYMid slice" clip-path="url(#c)"/>${left}${right}
 <path d="M${x1} ${y}C${m} ${y} ${m} ${t} ${e} ${t}V${t+h}C${m} ${t+h} ${m} ${y+h} ${x1} ${y+h}Z" fill="url(#s)"/><rect x="${e}" y="${t-10}" width="5" height="${h+20}" rx="2.500" fill="#0b0d14"/>
 <text x="0" y="${y+h/2-3}">Its own scripts</text><text class="p" x="0" y="${y+h/2+20}">preinst, postinst</text><text x="${e+30}" y="${t+h/2-3}">Never run</text><text class="p" x="${e+30}" y="${t+h/2+20}" style="font-family:Questrial;font-size:16px">A package can ask. Dragizy doesn’t listen.</text>`;
}

const win=$('#win'),app=$('#app'),pic=app.querySelector('svg'),folder=$('#folder'),ghost=$('#ghost'),bar=$('#bar'),fill=bar.querySelector('i'),tick=bar.querySelector('path'),status=$('#status'),again=$('#again'),disk=[...document.querySelectorAll('#disk li')];
const calm=matchMedia('(prefers-reduced-motion:reduce)'), ease='cubic-bezier(.2,0,0,1)';
const go=(el,to,ms,easing=ease)=>el.animate(to,{duration:calm.matches?1:ms,easing,fill:'forwards'}).finished;
const wait=ms=>new Promise(r=>setTimeout(r,calm.matches?0:ms));
const say=(b,s)=>{status.querySelector('b').textContent=b;status.querySelector('span').textContent=s};
let busy=false,from=null,moved=false;

// The icon leaves its colours behind while you drag it.
const cv=$('#trail'),cx=cv.getContext('2d'),lanes=['#1b32e8','#2f55f5','#4f86ff','#86adff','#c9dcff','#fff1e2','#ffd0a6','#ffb27a','#ff8a58','#ff5a36','#e23a48','#c2185b'];
let last=null,raf=0,pts=[];
const fit=()=>{const d=Math.min(devicePixelRatio||1,2);cv.width=win.clientWidth*d;cv.height=win.clientHeight*d;cx.setTransform(d,0,0,d,0,0)};
function paint(){
  cx.clearRect(0,0,cv.width,cv.height); const now=performance.now(); pts=pts.filter(p=>now-p.t<620);
  if(pts.length>2){
    const n=lanes.length,size=pic.clientWidth*.86,step=size/n;
    const off=pts.map((p,i)=>{const a=pts[Math.max(0,i-3)],b=pts[Math.min(pts.length-1,i+3)],l=Math.hypot(b.x-a.x,b.y-a.y)||1;return[-(b.y-a.y)/l,(b.x-a.x)/l]});
    cx.lineCap='butt';cx.lineJoin='round';cx.lineWidth=step+.8;
    for(let k=0;k<n;k++){const d=(k-(n-1)/2)*step;cx.strokeStyle=lanes[k];
      for(let i=1;i<pts.length;i++){cx.globalAlpha=Math.max(0,1-(now-pts[i].t)/620)**1.500*(.75+.25*Math.sin(k*2.300));cx.beginPath();cx.moveTo(pts[i-1].x+off[i-1][0]*d,pts[i-1].y+off[i-1][1]*d);cx.lineTo(pts[i].x+off[i][0]*d,pts[i].y+off[i][1]*d);cx.stroke()}}
    cx.globalAlpha=1;
  }
  raf=pts.length?requestAnimationFrame(paint):0;
}
function mark(x,y){
  if(calm.matches)return;
  const t=performance.now(); if(last){const l=Math.hypot(x-last.x,y-last.y),n=Math.ceil(l/7);for(let i=1;i<=n;i++)pts.push({x:last.x+(x-last.x)*i/n,y:last.y+(y-last.y)*i/n,t})}
  last={x,y}; if(!raf)raf=requestAnimationFrame(paint);
}

async function install(){
  if(busy)return; busy=true;
  const w=win.getBoundingClientRect(),f=folder.querySelector('svg').getBoundingClientRect();
  const x=f.left-w.left+f.width/2,y=f.top-w.top+f.height/2,mid=w.width/2,long=Math.min(280,w.width-72);
  const at=(c,W,H,r)=>({left:c-W/2+'px',top:y-H/2+'px',width:W+'px',height:H+'px',borderRadius:r+'px'});
  ghost.innerHTML=folder.querySelector('svg').outerHTML;
  Object.assign(ghost.style,{display:'block',left:x-f.width/2+'px',top:y-f.height/2+'px',width:f.width+'px'});
  ghost.firstChild.style.cssText='width:100%;display:block';
  tick.style.strokeDasharray=1; tick.style.strokeDashoffset=1; tick.style.opacity=0;
  folder.classList.remove('over'); folder.style.visibility='hidden'; win.classList.add('gone');
  say('Installing Demo App','Putting the app in place'); $('#disk-t').textContent='Writing to your home folder';
  const trip=go(ghost,[{translate:'0'},{translate:mid-x+'px'}],400);
  await wait(200);
  bar.style.display='block';
  go(ghost,[{opacity:1},{opacity:0}],130,'ease-out');
  bar.animate([{opacity:0},{opacity:1}],{duration:60});
  await Promise.all([trip,go(bar,[{...at(mid,92,66,10),background:'#a4caee'},{...at(mid,long,10,5),background:'#00000022'}],400)]);
  status.classList.add('on'); disk[0].classList.add('on');
  await go(fill,[{width:'0%'},{width:'55%'}],380); say('Installing Demo App','Adding it to your apps'); disk[1].classList.add('on');
  await wait(110); disk[2].classList.add('on');
  await go(fill,[{width:'55%'},{width:'100%'}],380); disk[3].classList.add('on');
  say('Demo App is ready','Now picture that with every app you download.'); $('#disk-t').textContent='Four places, all yours';
  again.classList.add('on');
  go(fill,[{background:getComputedStyle(fill).backgroundColor},{background:'#26a269'}],300,'ease-out');
  const round=go(bar,[at(mid,long,10,5),at(mid,72,72,36)],400);
  await wait(150); tick.style.opacity=1; await Promise.all([round,go(tick,[{strokeDashoffset:1},{strokeDashoffset:0}],250,'ease-out')]);
}
function reset(){
  for(const el of [ghost,bar,fill,tick])el.getAnimations().forEach(a=>a.cancel());
  ghost.style.display=bar.style.display='none'; folder.style.visibility=''; pic.style.translate='';
  status.classList.remove('on'); again.classList.remove('on'); win.classList.remove('gone'); disk.forEach(d=>d.classList.remove('on'));
  $('#disk-t').textContent='Nothing in your home folder yet'; busy=false; app.focus({preventScroll:true});
}
again.addEventListener('click',reset);
const over=e=>{const r=folder.getBoundingClientRect();return e.clientX>r.left&&e.clientX<r.right&&e.clientY>r.top&&e.clientY<r.bottom};
let home=[0,0];
app.addEventListener('pointerdown',e=>{if(busy||e.button)return;fit();const w=win.getBoundingClientRect(),r=pic.getBoundingClientRect();home=[r.left-w.left+r.width/2,r.top-w.top+r.height/2];last={x:home[0],y:home[1]};from=[e.clientX,e.clientY];moved=false;app.setPointerCapture(e.pointerId);app.classList.add('held')});
app.addEventListener('pointermove',e=>{if(!from)return;const dx=e.clientX-from[0],dy=e.clientY-from[1];if(Math.hypot(dx,dy)>5)moved=true;pic.style.translate=`${dx}px ${dy}px`;mark(home[0]+dx,home[1]+dy);folder.classList.toggle('over',over(e))});
const end=e=>{if(!from)return;const hit=e.type==='pointerup'&&moved&&over(e);from=last=null;app.classList.remove('held');folder.classList.remove('over');if(hit){install();pic.style.translate=''}else pic.style.translate='0 0'};
app.addEventListener('pointerup',end); app.addEventListener('pointercancel',end);
app.addEventListener('dragstart',e=>e.preventDefault());
app.addEventListener('click',()=>{if(!moved)install();moved=false});

$('#copy').addEventListener('click',async e=>{const b=e.currentTarget;try{await navigator.clipboard.writeText($('#line').textContent);b.textContent='Copied'}catch{getSelection().selectAllChildren($('#line'));b.textContent='Press Ctrl+C'}setTimeout(()=>b.textContent='Copy',2000)});
}
