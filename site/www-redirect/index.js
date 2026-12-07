// www.nilk.dev → nilk.dev, keeping the path and query (permanent redirect).
export default {
  fetch(request) {
    const url = new URL(request.url);
    url.hostname = "nilk.dev";
    url.protocol = "https:";
    url.port = "";
    return Response.redirect(url.toString(), 301);
  },
};
