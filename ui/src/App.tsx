import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { Redirect, Route, Router, Switch } from "wouter";
import { useHashLocation } from "wouter/use-hash-location";
import { AppShell } from "./components/AppShell";
import { Button } from "./components/ui/button";
import { api, type ToolId } from "./lib/api";
import { About } from "./routes/About";
import { Connections } from "./routes/Connections";
import { ConnectStep, ProjectConnect } from "./routes/ConnectStep";
import { ContinueIn } from "./routes/ContinueIn";
import { FindTheMoment } from "./routes/FindTheMoment";
import { FindTools } from "./routes/FindTools";
import { HandoffPage } from "./routes/HandoffPage";
import { Home } from "./routes/Home";
import { PackPage } from "./routes/PackPage";
import { PickBrain } from "./routes/PickBrain";
import { Problems } from "./routes/Problems";
import { ProjectPage } from "./routes/ProjectPage";
import { Projects } from "./routes/Projects";
import { QuickCheck } from "./routes/QuickCheck";
import { SafeStopBack } from "./routes/SafeStopBack";
import { Scoreboard } from "./routes/Scoreboard";
import { SessionDetail } from "./routes/SessionDetail";
import { Sessions } from "./routes/Sessions";
import { Suggest } from "./routes/Suggest";
import { Welcome } from "./routes/Welcome";
import { WhyItBroke } from "./routes/WhyItBroke";
import { YourRules } from "./routes/YourRules";
import { t } from "./strings/en";

const queryClient = new QueryClient({
  defaultOptions: {
    queries: { retry: 1, refetchOnWindowFocus: false, staleTime: 5_000 },
  },
});

/** First screen: onboarding until it's done, then Home. */
function Start() {
  const config = useQuery({
    queryKey: ["config"],
    queryFn: api.config,
    retry: 4,
    retryDelay: (attempt) => Math.min(500 * 2 ** attempt, 4_000),
  });
  if (config.isPending) return <div className="min-h-screen bg-paper" aria-busy="true" />;
  if (config.isError) {
    // Never restart setup just because Grace's engine answered late.
    return (
      <div className="grid min-h-screen place-items-center bg-paper p-8">
        <div role="alert" className="max-w-md text-center">
          <p className="text-base">{t.start.unreachable}</p>
          <Button className="mt-4" onClick={() => void config.refetch()}>
            {t.start.retry}
          </Button>
        </div>
      </div>
    );
  }
  return <Redirect to={config.data.onboarding_done ? "/home" : "/welcome"} />;
}

export function App() {
  return (
    <QueryClientProvider client={queryClient}>
      <Router hook={useHashLocation}>
        <Switch>
          <Route path="/welcome">
            <Welcome />
          </Route>
          <Route path="/welcome/tools">
            <FindTools />
          </Route>
          <Route path="/welcome/rules">
            <YourRules />
          </Route>
          <Route path="/welcome/connect/:id">
            {(params) => <ConnectStep projectId={Number(params.id)} />}
          </Route>
          <Route path="/welcome/brain">
            <PickBrain />
          </Route>
          <Route path="/home">
            <AppShell>
              <Home />
            </AppShell>
          </Route>
          <Route path="/projects">
            <AppShell>
              <Projects />
            </AppShell>
          </Route>
          <Route path="/projects/:id/connect">
            {(params) => (
              <AppShell>
                <ProjectConnect projectId={Number(params.id)} />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id/continue/:to/from/:from">
            {(params) => (
              <AppShell>
                <ContinueIn
                  project={Number(params.id)}
                  to={params.to as ToolId}
                  from={params.from as ToolId}
                />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id/continue/:to">
            {(params) => (
              <AppShell>
                <ContinueIn project={Number(params.id)} to={params.to as ToolId} />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id/pack">
            {(params) => (
              <AppShell>
                <PackPage key={params.id} id={Number(params.id)} />
              </AppShell>
            )}
          </Route>
          <Route path="/handoffs/:mark">
            {(params) => (
              <AppShell>
                <HandoffPage key={params.mark} mark={params.mark} />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id/quick-check">
            {(params) => (
              <AppShell>
                <QuickCheck key={params.id} id={Number(params.id)} />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id/overview">
            {(params) => (
              <AppShell>
                <ProjectPage id={Number(params.id)} tab="overview" />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id/safe-stop/:checkpoint">
            {(params) => (
              <AppShell>
                <SafeStopBack
                  key={params.checkpoint}
                  project={Number(params.id)}
                  checkpoint={params.checkpoint}
                />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id/safe-stop">
            {(params) => (
              <AppShell>
                <ProjectPage id={Number(params.id)} tab="safe-stop" />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id/tasks">
            {(params) => (
              <AppShell>
                <ProjectPage id={Number(params.id)} tab="tasks" />
              </AppShell>
            )}
          </Route>
          <Route path="/projects/:id">
            {(params) => (
              <AppShell>
                <ProjectPage id={Number(params.id)} />
              </AppShell>
            )}
          </Route>
          <Route path="/problems">
            <AppShell>
              <Problems />
            </AppShell>
          </Route>
          <Route path="/problems/:id/moment">
            {(params) => (
              <AppShell>
                <FindTheMoment id={Number(params.id)} />
              </AppShell>
            )}
          </Route>
          <Route path="/problems/:id">
            {(params) => (
              <AppShell>
                <WhyItBroke id={Number(params.id)} />
              </AppShell>
            )}
          </Route>
          <Route path="/suggest">
            <AppShell>
              <Suggest />
            </AppShell>
          </Route>
          <Route path="/scoreboard/:days?/:project?">
            {(params) => (
              <AppShell>
                <Scoreboard days={params.days} project={params.project} />
              </AppShell>
            )}
          </Route>
          <Route path="/connections">
            <AppShell>
              <Connections />
            </AppShell>
          </Route>
          <Route path="/about">
            <AppShell>
              <About />
            </AppShell>
          </Route>
          <Route path="/sessions">
            <AppShell>
              <Sessions />
            </AppShell>
          </Route>
          <Route path="/sessions/:id/line/:line">
            {(params) => (
              <AppShell>
                <SessionDetail id={Number(params.id)} line={Number(params.line)} />
              </AppShell>
            )}
          </Route>
          <Route path="/sessions/:id">
            {(params) => (
              <AppShell>
                <SessionDetail id={Number(params.id)} />
              </AppShell>
            )}
          </Route>
          <Route>
            <Start />
          </Route>
        </Switch>
      </Router>
    </QueryClientProvider>
  );
}
