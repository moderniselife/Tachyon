const http=require('http'),fs=require('fs'),path=require('path');
const mime={'.mp4':'video/mp4','.mkv':'video/x-matroska','.m3u8':'application/vnd.apple.mpegurl','.ts':'video/mp2t'};
http.createServer((q,r)=>{
  const u=q.url.split('?')[0]; const done=(c,b)=>{console.log(new Date().toISOString(),q.method,q.url,q.headers.range||'',c);r.writeHead(c,{'content-type':'application/json'});r.end(b)};
  let m;
  if(m=u.match(/\/titles\/(\w+)\/play$/)){
    let b='';q.on('data',d=>b+=d).on('end',()=>{console.log('PROFILE',b);const id=m[1],hls=id==='hls',ext=(id==='mp4'?'.mp4':'.mkv');
      done(200,JSON.stringify({id:'s'+id,title:{id,kind:'episode',title:'Test '+id,showTitle:'Show',code:'S01 E01'},url:'/m/'+id+ext,mime:mime[ext],container:ext.slice(1),startMs:0,durationMs:30000,ready:true,method:hls?'remux':'direct',hlsUrl:hls?'/m/hls.m3u8':null,tracks:[{index:0,type:'video',codec:'h264'},{index:1,type:'audio',codec:'aac',default:true}],chapters:[{startMs:0,endMs:15000,title:'One'},{startMs:15000,endMs:30000,title:'Two'}],markers:{introStartMs:2000,introEndMs:6000,creditsStartMs:25000},next:{id:'mp4',kind:'episode',title:'Next',showTitle:'Show',code:'S01 E02'},subtitles:[]}))});return;}
  if(m=u.match(/^\/m\/([\w.]+)$/)){const f=path.join(__dirname,'m',m[1]);if(!fs.existsSync(f))return done(404,'{}');const n=fs.statSync(f).size;const g=/bytes=(\d+)-(\d*)/.exec(q.headers.range||'');const h={'content-type':mime[path.extname(f)]||'application/octet-stream','accept-ranges':'bytes'};
    console.log(new Date().toISOString(),q.method,q.url,q.headers.range||'');
    if(g){const a=+g[1],z=g[2]?Math.min(+g[2],n-1):n-1;if(a>=n){r.writeHead(416,{'content-range':'bytes */'+n});return r.end()}r.writeHead(206,{...h,'content-range':`bytes ${a}-${z}/${n}`,'content-length':z-a+1});return q.method==='HEAD'?r.end():fs.createReadStream(f,{start:a,end:z}).pipe(r)}
    r.writeHead(200,{...h,'content-length':n});return q.method==='HEAD'?r.end():fs.createReadStream(f).pipe(r)}
  if(/crashes/.test(u)){let b='';q.on('data',d=>b+=d).on('end',()=>{console.log('CRASH REPORT',b);done(204,'')});return}
  q.resume();done(/crashes|progress|stop/.test(u)?204:404,'{}');
}).listen(8790,()=>console.log('up'));
