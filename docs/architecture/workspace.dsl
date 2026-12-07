workspace "AI Companion" "C4 architecture and LangGraph workflow" {

    model {

        user = person "User"

        companion = softwareSystem "AI Companion" {

            cli = container "Rust CLI" "Terminal application" "Rust" {

                terminal = component "Terminal Display" "Accepts user messages and displays responses" "Rust"

                session = component "Session Manager" "Keeps session memory" "Rust"

                conversation = component "Conversation Manager" "Selects conversations and submits messages" "Rust"

                apiClient = component "API Client" "Handles HTTP communication" "Rust"

                renderer = component "Response Renderer" "Formats AI responses" "Rust"
            }

            backend = container "Python Application" "Application backend" "Python / FastAPI" {

                router = component "API Router" "Receives HTTP/JSON requests" "FastAPI"

                messageHandler = component "Message Handler" "Handles incoming messages" "Python"

                conversationManager = component "Conversation Manager" "Manages conversations" "Python"

                authentication = component "Authentication Manager" "Manages user authentication" "Python"

                jobProducer = component "Job Producer" "Submits jobs to the queue" "Python"

                databaseLayer = component "Database Layer" "Handles database communication" "Python"

                resultManager = component "Result Manager" "Manages job results" "Python"
            }

            queue = container "Rust Job Queue" "Manages asynchronous jobs" "Rust" {

                tcpServer = component "TCP Server" "Handles TCP connections" "Rust"

                protocolParser = component "Protocol Parser" "Parses ADD, TAKE and CONFIRM commands" "Rust"

                queueManager = component "Queue Manager" "Manages queue operations" "Rust"

                retryManager = component "Retry / Timeout Manager" "Handles retries and timeouts" "Rust"

                jobStore = component "In-Memory Job Store" "Stores jobs in memory" "Rust"

                persistenceManager = component "File Persistence Manager" "Manages persistent queue data" "Rust"
            }

            worker = container "Python AI Worker" "Processes AI jobs" "Python / LangGraph" {

                receiveJob = component "Receive Job from Queue" "Receives a job using TAKE" "Python"

                loadContext = component "Load Conversation Context" "Loads conversation context" "LangGraph"

                analyzeMessage = component "Analyze User Message" "Analyzes the incoming message" "LangGraph"

                buildPrompt = component "Build Prompt" "Constructs the prompt" "LangGraph"

                callGemini = component "Call Gemini API" "Generates an AI response" "LangGraph"

                saveResponse = component "Save AI Response" "Saves the response to PostgreSQL" "Python"

                confirmJob = component "Confirm Job" "Confirms the completed job" "Python"
            }

            database = container "PostgreSQL" "Stores application data" "PostgreSQL" {
                tags "Database"
            }

            queueFile = container "Queue Data File" "Stores persistent queue data" "Local Filesystem" {
                tags "File Storage"
            }
        }

        llm = softwareSystem "External LLM" "Gemini API" {
            tags "External System"
        }

        // C4 Level 2 — Container relationships

        user -> cli "Interacts with"

        cli -> backend "Sends requests" "HTTP / JSON"

        backend -> queue "Submits jobs" "TCP / Plain text"

        backend -> database "Reads and writes data"

        queue -> worker "Provides jobs"

        worker -> database "Reads context and saves responses"

        worker -> llm "Generates AI responses" "HTTPS"

        queue -> queueFile "Persists queue data"


        // C4 Level 3 — Rust CLI

        user -> terminal "Enters messages"

        terminal -> session "Manages session"

        terminal -> conversation "Handles conversation input"

        session -> apiClient "Sends session requests"

        conversation -> apiClient "Submits messages"

        conversation -> renderer "Provides response data"

        renderer -> terminal "Returns formatted response"

        apiClient -> router "Communicates with backend" "HTTP / JSON"


        // C4 Level 3 — FastAPI Backend

        router -> messageHandler "Routes message requests"

        router -> conversationManager "Routes conversation requests"

        router -> authentication "Routes authentication requests"

        messageHandler -> conversationManager "Manages conversation messages"

        messageHandler -> jobProducer "Requests job creation"

        conversationManager -> databaseLayer "Accesses conversation data"

        authentication -> databaseLayer "Accesses authentication data"

        jobProducer -> databaseLayer "Accesses job data"

        jobProducer -> queue "Submits jobs" "TCP / Plain text"

        databaseLayer -> database "Reads and writes data"

        resultManager -> queue "Communicates with queue"

        queue -> resultManager "Returns queue information"

        resultManager -> database "Accesses results"

        database -> resultManager "Returns results"


        // C4 Level 3 — Rust Job Queue

        worker -> tcpServer "Sends queue commands" "TCP"

        tcpServer -> worker "Returns queue responses" "TCP"

        tcpServer -> protocolParser "Passes incoming commands"

        protocolParser -> queueManager "Passes parsed commands"

        queueManager -> retryManager "Manages retries and timeouts"

        queueManager -> jobStore "Updates jobs"

        jobStore -> queueManager "Returns jobs"

        retryManager -> jobStore "Updates expired jobs"

        queueManager -> persistenceManager "Requests persistence"

        jobStore -> persistenceManager "Provides job data"

        persistenceManager -> jobStore "Restores job data"

        persistenceManager -> queueFile "Writes queue data"

        queueFile -> persistenceManager "Provides stored queue data"


        // LangGraph / AI Worker workflow

        receiveJob -> queue "Receives job" "TAKE"

        receiveJob -> loadContext "Passes job"

        loadContext -> analyzeMessage "Passes conversation context"

        analyzeMessage -> buildPrompt "Passes analyzed message"

        buildPrompt -> callGemini "Passes constructed prompt"

        callGemini -> llm "Calls Gemini API" "HTTPS"

        callGemini -> saveResponse "Passes generated response"

        saveResponse -> database "Saves AI response"

        saveResponse -> confirmJob "Passes completed job"

        confirmJob -> queue "Confirms job" "CONFIRM"
    }

    views {

        container companion "C2-Containers" {
            include *
            autoLayout tb
        }

        component cli "C3-RustCLI" {
            include user
            include terminal
            include session
            include conversation
            include apiClient
            include renderer
            include router
            autoLayout tb
        }

        component backend "C3-FastAPI" {
            include *
            autoLayout tb
        }

        component queue "C3-RustJobQueue" {
            include *
            autoLayout tb
        }

        component worker "LangGraph-Workflow" {
            include receiveJob
            include loadContext
            include analyzeMessage
            include buildPrompt
            include callGemini
            include saveResponse
            include confirmJob
            include queue
            include database
            include llm
            autoLayout tb
        }

        styles {

            element "Person" {
                shape Person
                background #08427b
                color #ffffff
            }

            element "Container" {
                background #1168bd
                color #ffffff
            }

            element "Component" {
                background #85bbf0
                color #000000
            }

            element "Database" {
                shape Cylinder
            }

            element "File Storage" {
                shape Cylinder
            }

            element "External System" {
                background #999999
                color #ffffff
            }

            relationship "Relationship" {
                color #707070
                thickness 2
            }
        }
    }
}