sap.ui.define([
  "sap/ui/core/mvc/Controller",
  "sap/m/MessageToast"
], function (Controller, MessageToast) {
  "use strict";

  return Controller.extend("cust.qm.lotworklist.controller.Worklist", {
    onInit: function () {
      // Initializes local filter and view models
    },

    onSearch: function (oEvent) {
      var sQuery = oEvent.getParameter("query");
      this.getView().byId("lotsTable").getBinding("items").filter(sQuery);
    },

    onApproveLot: function (oEvent) {
      var oCtx = oEvent.getSource().getBindingContext();
      var iDefects = oCtx.getProperty("DefectCount");
      if (iDefects > 0) {
        // Business rule: lots with open defects require Conditional Review instead of full approval
        oCtx.setProperty("UsageDecisionStatus", "Conditional Review");
        oCtx.setProperty("StatusCriticality", 2);
        MessageToast.show("Lot has open defects — routed to Conditional Review.");
      } else {
        oCtx.setProperty("UsageDecisionStatus", "Approved");
        oCtx.setProperty("StatusCriticality", 3);
        MessageToast.show("Usage decision approved.");
      }
    },

    onBlockStock: function (oEvent) {
      var oCtx = oEvent.getSource().getBindingContext();
      oCtx.setProperty("UsageDecisionStatus", "Blocked");
      oCtx.setProperty("StatusCriticality", 1);
      MessageToast.show("Lot stock blocked.");
    },

    onEscalate: function (oEvent) {
      var oCtx = oEvent.getSource().getBindingContext();
      oCtx.setProperty("IsUrgent", true);
      MessageToast.show("Escalated lot to QM engineering lead.");
    }
  });
});
