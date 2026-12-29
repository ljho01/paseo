// One diagram of every type Mermaid documents, and some that are hard to draw.
// daemon.mjs seeds them when it is started with --mermaid.

export const DIAGRAMS = {
  flowchart: `flowchart TD
  A[Start] --> B{Is it working?}
  B -->|Yes| C([Ship it])
  B -->|No| D[[Read the logs]]
  D --> E[(Database)]
  E -.-> F((Retry))
  F ==> B
  C --> G>Announce]
  G --> H{{Collect feedback}}
  H --> I[/Input/]
  I --> J[\\Output\\]
  J --> K[/Trapezoid\\]
  K --> L(((Done)))`,
  subgraphs: `flowchart LR
  subgraph client [Client]
    direction TB
    UI[User interface] --> Store[Local store]
  end
  subgraph server [Server]
    direction TB
    API[API gateway] --> Queue[Job queue]
    Queue --> Worker[Worker pool]
  end
  Store -- sync --> API
  Worker -. events .-> UI
  classDef hot fill:#fde68a,stroke:#b45309,stroke-width:2px,color:#7c2d12
  class Queue,Worker hot
  style UI fill:#bbf7d0,stroke:#15803d
  linkStyle 0 stroke:#dc2626,stroke-width:3px`,
  multilingual: `flowchart LR
  A["사용자 요청을 받습니다"] --> B{"유효한가요?"}
  B -->|"예"| C["데이터베이스에 저장하고 결과를 돌려줍니다"]
  B -->|"아니요"| D["エラーを返す"]
  C --> E["完成 🚀"]
  D --> F["**bold** and *italic* text<br/>on two lines"]`,
  sequence: `sequenceDiagram
  autonumber
  actor User
  participant App
  participant Daemon as Local daemon
  participant DB
  User->>App: Open workspace
  App->>+Daemon: Fetch timeline
  Daemon-->>-App: 128 entries
  Note over App,Daemon: The socket stays open
  loop Every second
    App->>Daemon: Ping
    Daemon--)App: Pong
  end
  alt Cached
    App-->>User: Show at once
  else Not cached
    App-xDB: Give up
  end
  Note right of User: 한국어 메모`,
  class: `classDiagram
  direction LR
  class Animal {
    +String name
    +int age
    +isMammal() bool
    +mate(other) Animal
  }
  class Duck {
    +String beakColor
    +swim()
    +quack()$
  }
  class Fish {
    -int sizeInFeet
    -canEat()*
  }
  Animal <|-- Duck : inherits
  Animal <|.. Fish
  Duck "1" o-- "many" Egg : lays
  Fish *-- Fin
  note for Duck "can fly"`,
  state: `stateDiagram-v2
  [*] --> Idle
  Idle --> Running : start
  state Running {
    [*] --> Loading
    Loading --> Ready
    Ready --> Loading : refresh
    --
    [*] --> Watching
  }
  Running --> Check
  Check --> Idle : ok
  Check --> Failed : error
  Failed --> [*]
  note right of Failed
    Needs a person
  end note`,
  er: `erDiagram
  CUSTOMER ||--o{ ORDER : places
  ORDER ||--|{ LINE_ITEM : contains
  CUSTOMER }|..|{ ADDRESS : uses
  CUSTOMER {
    string name PK "the full name"
    string email UK
    int age
  }
  ORDER {
    int id PK
    string customer FK
    date created
  }`,
  journey: `journey
  title My working day
  section Go to work
    Make tea: 5: Me
    Go upstairs: 3: Me
    Do work: 1: Me, Cat
  section Go home
    Go downstairs: 5: Me
    Sit down: 5: Me`,
  gantt: `gantt
  title Release plan
  dateFormat YYYY-MM-DD
  excludes weekends
  section Build
  Design :done, a1, 2026-01-05, 10d
  Implement :active, a2, after a1, 20d
  Critical fix :crit, 12d
  section Ship
  Beta : 2026-02-20, 12d
  Freeze :milestone, 2026-03-10, 0d
  Release :crit, 5d`,
  pie: `pie showData
  title Pets adopted by volunteers
  "Dogs" : 386
  "Cats" : 85.9
  "Rats" : 15
  "고양이" : 60`,
  quadrant: `quadrantChart
  title Reach and engagement of campaigns
  x-axis Low Reach --> High Reach
  y-axis Low Engagement --> High Engagement
  quadrant-1 We should expand
  quadrant-2 Need to promote
  quadrant-3 Re-evaluate
  quadrant-4 May be improved
  Campaign A: [0.3, 0.6]
  Campaign B: [0.45, 0.23]
  Campaign C: [0.57, 0.69]
  Campaign D: [0.78, 0.34]`,
  requirement: `requirementDiagram
  requirement test_req {
    id: 1
    text: the test text.
    risk: high
    verifymethod: test
  }
  functionalRequirement test_req2 {
    id: 1.1
    text: the second test text.
    risk: low
    verifymethod: inspection
  }
  element test_entity {
    type: simulation
  }
  test_entity - satisfies -> test_req2
  test_req - traces -> test_req2`,
  gitgraph: `gitGraph
  commit id: "init"
  commit
  branch develop
  checkout develop
  commit id: "feature" type: HIGHLIGHT
  commit
  checkout main
  merge develop tag: "v1.0"
  commit type: REVERSE
  branch hotfix
  commit
  checkout main
  cherry-pick id: "feature"
  commit`,
  c4: `C4Context
  title System context for internet banking
  Enterprise_Boundary(b0, "Bank") {
    Person(customer, "Banking customer", "A customer of the bank, with personal accounts.")
    System(banking, "Internet banking", "Lets customers view their accounts.")
    SystemDb_Ext(mainframe, "Mainframe", "Stores all core banking information.")
  }
  System_Ext(mail, "E-mail system", "The internal mail system.")
  Rel(customer, banking, "Uses")
  BiRel(banking, mainframe, "Reads", "XML/HTTPS")
  Rel(banking, mail, "Sends e-mails", "SMTP")`,
  mindmap: `mindmap
  root((Paseo))
    Clients
      Desktop
      Phone
      Web
    Daemon
      Agents
      Timeline
    한국어 가지
      잎 하나
      잎 둘`,
  timeline: `timeline
  title History of social media
  2002 : LinkedIn
  2004 : Facebook : Google
  2005 : YouTube
  section Later
    2006 : Twitter
    2010 : Instagram : Pinterest`,
  sankey: `sankey-beta
Agricultural waste,Bio-conversion,124.729
Bio-conversion,Liquid,0.597
Bio-conversion,Losses,26.862
Bio-conversion,Solid,280.322
Bio-conversion,Gas,81.144
Coal imports,Coal,11.606
Coal reserves,Coal,63.965
Coal,Solid,75.571`,
  xychart: `xychart-beta
  title "Sales revenue"
  x-axis [jan, feb, mar, apr, may, jun, jul, aug, sep, oct, nov, dec]
  y-axis "Revenue (in $)" 4000 --> 11000
  bar [5000, 6000, 7500, 8200, 9500, 10500, 11000, 10200, 9200, 8500, 7000, 6000]
  line [5000, 6000, 7500, 8200, 9500, 10500, 11000, 10200, 9200, 8500, 7000, 6000]`,
  block: `block-beta
  columns 3
  a["A wide block"]:3
  b("Rounded") c[("Store")] d{{"Hexagon"}}
  block:group:2
    columns 2
    e f
  end
  g(("Circle"))
  a --> c
  c -- "label" --> g`,
  packet: `packet-beta
  title UDP packet
  0-15: "Source port"
  16-31: "Destination port"
  32-47: "Length"
  48-63: "Checksum"
  64-95: "Data (variable length)"`,
  kanban: `kanban
  Todo
    [Create documentation]
    docs[Write the release notes]
  id7[In progress]
    id6[Create a renderer that works in every case]
  id9[Ready for deploy]
    id8[Design the grammar]`,
  architecture: `architecture-beta
  group api(cloud)[API]
  service db(database)[Database] in api
  service disk1(disk)[Storage] in api
  service disk2(disk)[Archive] in api
  service server(server)[Server] in api
  service gateway(internet)[Gateway]
  db:L -- R:server
  disk1:T -- B:server
  disk2:T -- B:db
  gateway:R --> L:server`,
  radar: `radar-beta
  title Grades
  axis m["Math"], s["Science"], e["English"]
  axis h["History"], g["Geography"], a["Art"]
  curve a["Alice"]{85, 90, 80, 70, 75, 90}
  curve b["Bob"]{70, 75, 85, 80, 90, 85}
  max 100
  min 0`,
  treemap: `treemap-beta
"Products"
  "Electronics"
    "Phones": 50
    "Computers": 30
    "Accessories": 20
  "Clothing"
    "Men's": 40
    "Women's": 40`,
  treeview: `treeView-beta
  "packages"
    "app"
      "index.ts"
      "routes.ts"
    "server"
      "main.ts"
  "README.md"`,
  venn: `venn-beta
  title Skills
  set A["Design"]
  set B["Code"]
  set C["Product"]
  union A,B["Frontend"]
  union B,C["Platform"]
  union A,B,C["Founder"]`,
  ishikawa: `ishikawa-beta
  Late delivery
    People
      Too few drivers
      Training
    Process
      Manual routing
    Equipment
      Old trucks
        No spare parts
    Environment
      Traffic`,
  wardley: `wardley-beta
title Tea shop
anchor Business [0.95, 0.63]
component Cup of tea [0.79, 0.61]
component Tea [0.63, 0.81]
component Hot water [0.52, 0.80]
component Kettle [0.43, 0.35]
component Power [0.1, 0.7]
Business -> Cup of tea
Cup of tea -> Tea
Cup of tea -> Hot water
Hot water -> Kettle
Kettle -> Power
evolve Kettle 0.62`,
  cynefin: `cynefin-beta
  title Ways to decide
  complex
    "Try small experiments"
  complicated
    "Ask an expert"
  clear
    "Follow the checklist"
  chaotic
    "Act first"
  complicated --> clear : "Write it down"`,
  eventmodeling: `eventmodeling
tf 01 ui CartUI
tf 02 cmd AddItem
tf 03 evt ItemAdded
tf 04 rmo CartItems ->> 03
tf 05 ui CartPage`,
  railroad: `railroad-ebnf-beta
digit = "0" | "1" | "2" ;
number = [ "-" ] , digit , { digit } ;
expression = number , { ( "+" | "-" ) , number } ;`,
  swimlane: `swimlane-beta LR
  subgraph customer [Customer]
    A[Order] --> B[Pay]
  end
  subgraph shop [Shop]
    C[Pack] --> D[Send]
  end
  B --> C`,
};

const fence = (source) => `\`\`\`mermaid\n${source}\n\`\`\``;

/** Messages about more than one diagram type: what is around a diagram, and what is none. */
const MESSAGES = {
  text: `A diagram between two paragraphs:

${fence("flowchart LR\n  A[Read] --> B{Valid?}\n  B -->|yes| C[Parse]\n  B -->|no| D[Report]")}

It keeps the space of a code block above and below.`,
  invalid: `This one does not parse:

${fence("flowchart LR\n  A[Read --> B")}

This one is refused, because its shapes can load pictures:

${fence('flowchart LR\n  A@{ shape: rounded, label: "Read" } --> B')}`,
};

export const MERMAID_AGENTS = [
  ...Object.entries(DIAGRAMS).map(([name, source]) => [name, fence(source)]),
  ...Object.entries(MESSAGES),
].map(([name, response]) => ({
  title: `Mermaid ${name}`,
  prompt: `Mermaid ${name}`,
  providerOptions: { mockAssistantResponse: response },
}));

/** Workspace files: every diagram in one document. */
export function mermaidFiles() {
  const text = Object.entries(DIAGRAMS).map(([name, source]) => `## ${name}\n\n${fence(source)}`);
  return { "docs/diagrams.md": `# Diagrams\n\n${text.join("\n\n")}\n` };
}
