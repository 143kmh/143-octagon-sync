import http from "node:http";
export const RELAY_PATH = "/api/octagon/desktop-relay";
const REQ = "message/ohttp-req", RES = "message/ohttp-res";
const REQUEST_LIMIT = 1024 * 1024 + 2048, RESPONSE_LIMIT = 128 * 1024 + 2048;
let active = 0;
const empty = (res, code) => {
  if (res.headersSent) return res.destroy();
  res.writeHead(code, {"cache-control":"no-store","content-length":"0"}).end();
};
const read = (stream, max) => new Promise((resolve,reject) => {
  const chunks = []; let length = 0;
  stream.on("data",chunk=>{
    length += chunk.length;
    if (length > max) { stream.pause(); reject(413); }
    else chunks.push(chunk);
  });
  stream.once("end",()=>resolve(Buffer.concat(chunks,length)));
  stream.once("aborted",()=>reject(400));
  stream.once("error",()=>reject(400));
});
export function handleOctagonRelay(req, res) {
  if (req.url !== RELAY_PATH) return false;
  if (req.method!=="POST" || req.headers["content-type"]!==REQ) {
    empty(res, req.method==="POST" ? 415 : 405); return true;
  }
  const len = req.headers["content-length"];
  if (len!==undefined && (!/^\d+$/.test(len) || Number(len)>REQUEST_LIMIT)) {
    empty(res,413);return true;
  }
  if (active>=16) {empty(res,429);return true;}
  active++;
  let upstream, complete = false;
  const timer = setTimeout(()=>{if(!complete)empty(res,504);upstream?.destroy();},15500);
  const finish = () => {
    if (complete) return;
    complete=true;active--;clearTimeout(timer);
    if (!res.writableFinished) upstream?.destroy();
  };
  res.once("close",finish);res.once("finish",finish);
  read(req,REQUEST_LIMIT).then(body=>{
    if (complete) return;
    if (!body.length) return empty(res,400);
    upstream = http.request({
      hostname:"octagon-ohttp-gateway",port:8080,method:"POST",path:RELAY_PATH,
      headers: {"content-type":REQ,"content-length":String(body.length),accept:RES},
    }, reply=>{
      if (reply.statusCode!==200) {
        reply.destroy();
        return empty(res,[400,408,413,429,502,503].includes(reply.statusCode)?reply.statusCode:502);
      }
      if (reply.headers["content-type"]!==RES){reply.destroy();return empty(res,502);}
      read(reply,RESPONSE_LIMIT).then(data=>{
        if (!complete) res.writeHead(200,{"content-type":RES,"content-length":String(data.length),"cache-control":"no-store"}).end(data);
      }).catch(()=>{reply.destroy();if(!complete)empty(res,502);});
    });
    upstream.once("error",()=>{if(!complete)empty(res,502);});
    upstream.end(body);
  }).catch(code=>{if(!complete)empty(res,code===413?413:400);});
  return true;
}
